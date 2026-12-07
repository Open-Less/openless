//! Real HTTP/Core device-flow contract. Only the secure storage boundary is fake.
use futures_util::future::BoxFuture;
use openless_core::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[derive(Default)]
struct PersistentStore {
    inner: InMemoryCredentialStore,
    fail_write: AtomicBool,
}
impl CredentialStore for PersistentStore {
    fn supports_device_flow_persistence(&self) -> bool {
        true
    }
    fn status(
        &self,
        p: UserPreferences,
    ) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        self.inner.status(p)
    }
    fn read(
        &self,
        k: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        self.inner.read(k)
    }
    fn write(
        &self,
        k: CredentialKey,
        v: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        if self.fail_write.load(Ordering::Relaxed) {
            return Box::pin(async {
                Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "test secure write denied",
                ))
            });
        }
        self.inner.write(k, v)
    }
    fn remove(&self, k: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        self.inner.remove(k)
    }
}
fn pending() -> CredentialKey {
    CredentialKey::new(CredentialNamespace::Application, None, "github.device_flow").unwrap()
}
fn backend(origin: &str, store: Arc<PersistentStore>, dir: &std::path::Path) -> OpenLessBackend {
    let mut config = MarketplaceConfig::new(origin).unwrap();
    config.github_device_code_url = format!("{origin}/device").parse().unwrap();
    config.github_access_token_url = format!("{origin}/token").parse().unwrap();
    config.github_user_url = format!("{origin}/user").parse().unwrap();
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = store;
    deps.marketplace_config = Some(config);
    OpenLessBackend::new(
        BackendConfig {
            data_dir: dir.into(),
            ..Default::default()
        },
        deps,
    )
    .unwrap()
}
async fn server(
    responses: Vec<(&'static str, u16, &'static str)>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let work = tokio::spawn(async move {
        for (path, status, body) in responses {
            let (mut socket, _) =
                tokio::time::timeout(std::time::Duration::from_secs(20), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
            let mut request = Vec::new();
            let mut buf = [0; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buf[..n]);
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&request[..end]).to_lowercase();
                    let size = header
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= end + 4 + size {
                        break;
                    }
                }
            }
            let request = String::from_utf8(request).unwrap();
            assert!(
                request.starts_with(&format!(
                    "{} {path} ",
                    if path == "/user" { "GET" } else { "POST" }
                )),
                "unexpected endpoint"
            );
            assert!(request.to_lowercase().contains("user-agent: openless/"));
            if path == "/device" {
                assert!(request.contains("client_id="));
                assert!(request.contains("scope=read%3Auser"));
            }
            if path == "/token" {
                assert!(request.contains("device_code=SECRET-DEVICE-CODE"));
                assert!(request
                    .contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"));
            }
            if path == "/user" {
                assert!(request
                    .to_lowercase()
                    .contains("authorization: bearer exchanged-token"));
            }
            let response=format!("HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (origin, work)
}
const DEVICE: &str = r#"{"device_code":"SECRET-DEVICE-CODE","user_code":"ABCD-EFGH","verification_uri":"https://github.com/login/device","expires_in":900,"interval":1}"#;
const TOKEN: &str = r#"{"access_token":"exchanged-token"}"#;
const USER: &str = r#"{"id":12345,"login":"verified-user"}"#;
fn directory() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("openless-oauth-recovery-{}", uuid::Uuid::new_v4()))
}
#[tokio::test]
async fn cold_start_restores_secret_flow_and_finishes_one_token_exchange_and_user_verification() {
    let (origin, server) = server(vec![
        ("/device", 200, DEVICE),
        ("/token", 200, TOKEN),
        ("/user", 200, USER),
    ])
    .await;
    let store = Arc::new(PersistentStore::default());
    let dir = directory();
    let b = backend(&origin, store.clone(), &dir);
    let flow = b.services().marketplace.start_device_flow().await.unwrap();
    assert!(!serde_json::to_string(&flow)
        .unwrap()
        .contains("SECRET-DEVICE-CODE"));
    let saved = store.read(pending()).await.unwrap().unwrap();
    assert!(saved.expose_secret().contains("SECRET-DEVICE-CODE"));
    drop(b);
    let b = backend(&origin, store.clone(), &dir);
    let resumed = b
        .services()
        .marketplace
        .resume_device_flow()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resumed.flow_id, flow.flow_id);
    assert_eq!(resumed.user_code, "ABCD-EFGH");
    assert!(matches!(
        b.services()
            .marketplace
            .poll_device_flow(flow.flow_id.clone())
            .await
            .unwrap(),
        OAuthPollResult::Pending
    ));
    tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
    assert!(
        matches!(b.services().marketplace.poll_device_flow(flow.flow_id).await.unwrap(),OAuthPollResult::Authorized{login} if login=="verified-user")
    );
    assert!(store.read(pending()).await.unwrap().is_none());
    assert!(
        b.services()
            .marketplace
            .auth_status()
            .await
            .unwrap()
            .signed_in
    );
    server.await.unwrap();
    drop(b);
    std::fs::remove_dir_all(dir).unwrap();
}
#[tokio::test]
async fn process_death_after_exchange_retries_verification_without_consuming_code_twice() {
    let (origin, server) = server(vec![
        ("/device", 200, DEVICE),
        ("/token", 200, TOKEN),
        ("/user", 503, "{}"),
        ("/user", 200, USER),
    ])
    .await;
    let store = Arc::new(PersistentStore::default());
    let dir = directory();
    let b = backend(&origin, store.clone(), &dir);
    let flow = b.services().marketplace.start_device_flow().await.unwrap();
    assert!(b
        .services()
        .marketplace
        .poll_device_flow(flow.flow_id.clone())
        .await
        .is_err());
    assert!(store
        .read(pending())
        .await
        .unwrap()
        .unwrap()
        .expose_secret()
        .contains("exchanged-token"));
    drop(b);
    let b = backend(&origin, store.clone(), &dir);
    b.services().marketplace.resume_device_flow().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
    assert!(matches!(
        b.services()
            .marketplace
            .poll_device_flow(flow.flow_id)
            .await
            .unwrap(),
        OAuthPollResult::Authorized { .. }
    ));
    assert!(store.read(pending()).await.unwrap().is_none());
    server.await.unwrap();
    drop(b);
    std::fs::remove_dir_all(dir).unwrap();
}
#[tokio::test]
async fn expiry_cancel_and_slow_down_have_durable_terminal_and_interval_state() {
    let (origin, server) = server(vec![
        ("/device", 200, DEVICE),
        ("/token", 200, r#"{"error":"slow_down"}"#),
    ])
    .await;
    let store = Arc::new(PersistentStore::default());
    let dir = directory();
    let b = backend(&origin, store.clone(), &dir);
    let flow = b.services().marketplace.start_device_flow().await.unwrap();
    assert!(matches!(
        b.services()
            .marketplace
            .poll_device_flow(flow.flow_id.clone())
            .await
            .unwrap(),
        OAuthPollResult::SlowDown
    ));
    let saved = store.read(pending()).await.unwrap().unwrap();
    let mut data: serde_json::Value = serde_json::from_str(saved.expose_secret()).unwrap();
    assert_eq!(data["interval"], 6);
    b.services()
        .marketplace
        .cancel_device_flow(Some(flow.flow_id))
        .await
        .unwrap();
    assert!(store.read(pending()).await.unwrap().is_none());
    data["expires_at_ms"] = serde_json::json!(1);
    store
        .write(pending(), SecretValue::new(data.to_string()))
        .await
        .unwrap();
    assert!(b
        .services()
        .marketplace
        .resume_device_flow()
        .await
        .unwrap()
        .is_none());
    assert!(store.read(pending()).await.unwrap().is_none());
    server.await.unwrap();
    drop(b);
    std::fs::remove_dir_all(dir).unwrap();
}
#[tokio::test]
async fn no_browser_ticket_can_escape_if_encrypted_persistence_fails() {
    let (origin, server) = server(vec![("/device", 200, DEVICE)]).await;
    let store = Arc::new(PersistentStore::default());
    store.fail_write.store(true, Ordering::Relaxed);
    let dir = directory();
    let b = backend(&origin, store.clone(), &dir);
    assert!(b.services().marketplace.start_device_flow().await.is_err());
    assert!(store.read(pending()).await.unwrap().is_none());
    server.await.unwrap();
    drop(b);
    std::fs::remove_dir_all(dir).unwrap();
}
