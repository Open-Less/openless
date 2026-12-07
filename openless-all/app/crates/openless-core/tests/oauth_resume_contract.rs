//! A new Core instance and a new vault adapter share only disk bytes. No old
//! registry/Arc survives the simulated process death.
use futures_util::future::BoxFuture;
use openless_core::*;
use std::{path::PathBuf, sync::Arc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct TestDiskVault(PathBuf);
impl CredentialStore for TestDiskVault {
    fn status(&self, prefs: UserPreferences) -> BoxFuture<'static, Result<CredentialsStatus, BackendError>> {
        InMemoryCredentialStore::default().status(prefs)
    }
    fn read(&self, key: CredentialKey) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        let path = self.0.join(key.account);
        Box::pin(async move { Ok(std::fs::read_to_string(path).ok().map(SecretValue::new)) })
    }
    fn write(&self, key: CredentialKey, value: SecretValue) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.0.join(key.account);
        Box::pin(async move { std::fs::write(path, value.expose_secret()).unwrap(); Ok(()) })
    }
    fn remove(&self, key: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        let path = self.0.join(key.account);
        Box::pin(async move { let _ = std::fs::remove_file(path); Ok(()) })
    }
}
fn backend(root: &std::path::Path, origin: &str) -> OpenLessBackend {
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = Arc::new(TestDiskVault(root.to_path_buf()));
    let mut config = MarketplaceConfig::new(origin).unwrap();
    config.github_device_code_url = format!("{origin}/device").parse().unwrap();
    config.github_access_token_url = format!("{origin}/token").parse().unwrap();
    config.github_user_url = format!("{origin}/user").parse().unwrap();
    deps.marketplace_config = Some(config);
    OpenLessBackend::new(BackendConfig { data_dir: root.join("core"), ..Default::default() }, deps).unwrap()
}
async fn server(bodies: Vec<&'static str>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for body in bodies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = vec![0; 8192];
            let mut len = 0;
            loop {
                let n = socket.read(&mut bytes[len..]).await.unwrap();
                len += n;
                let text = String::from_utf8_lossy(&bytes[..len]);
                if let Some(end) = text.find("\r\n\r\n") {
                    let content_len = text[..end].lines().find_map(|line| {
                        line.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())
                    }).unwrap_or(0);
                    if len >= end + 4 + content_len { break; }
                }
                assert!(n > 0);
            }
            requests.push(String::from_utf8_lossy(&bytes[..len]).to_string());
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
        requests
    });
    (origin, task)
}
const DEVICE: &str = r#"{"device_code":"private-device-code","user_code":"ABCD-EFGH","verification_uri":"https://github.com/login/device","expires_in":600,"interval":1}"#;
fn root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("oauth-resume-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap(); root
}

#[tokio::test]
async fn killed_process_restores_from_disk_and_exchanges_token_then_removes_pending() {
    let root = root();
    let (origin, server) = server(vec![DEVICE, r#"{"access_token":"saved-token"}"#, r#"{"login":"fixture-user"}"#]).await;
    let old = backend(&root, &origin);
    let started = old.services().marketplace.start_device_flow().await.unwrap();
    assert!(root.join("github_pending_device_flow").exists(), "must be durable before host opens browser");
    assert!(!serde_json::to_string(&started).unwrap().contains("private-device-code"));
    drop(old);
    let fresh = backend(&root, &origin);
    let restored = fresh.services().marketplace.resume_device_flow().await.unwrap().unwrap();
    assert_eq!(restored.flow_id, started.flow_id);
    assert_eq!(restored.user_code, "ABCD-EFGH");
    assert!(restored.expires_in_secs <= started.expires_in_secs);
    assert_eq!(fresh.services().marketplace.poll_device_flow(restored.flow_id.clone()).await.unwrap(), OAuthPollResult::Pending);
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(fresh.services().marketplace.poll_device_flow(restored.flow_id).await.unwrap(), OAuthPollResult::Authorized { login: "fixture-user".into() });
    assert!(!root.join("github_pending_device_flow").exists());
    assert!(fresh.services().marketplace.resume_device_flow().await.unwrap().is_none());
    assert!(fresh.services().marketplace.auth_status().await.unwrap().signed_in);
    let requests = server.await.unwrap();
    assert!(requests[1].contains("device_code=private-device-code"));
    assert!(requests[2].contains("Bearer saved-token"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn expired_and_cancelled_sessions_are_removed_and_never_restored() {
    for expire in [false, true] {
        let root = root();
        let (origin, server) = server(vec![DEVICE]).await;
        let old = backend(&root, &origin);
        let flow = old.services().marketplace.start_device_flow().await.unwrap();
        drop(old);
        let pending_path = root.join("github_pending_device_flow");
        if expire {
            let mut pending: serde_json::Value = serde_json::from_slice(&std::fs::read(&pending_path).unwrap()).unwrap();
            pending["expires_at"] = serde_json::json!(1);
            std::fs::write(&pending_path, serde_json::to_vec(&pending).unwrap()).unwrap();
        }
        let fresh = backend(&root, &origin);
        if !expire {
            fresh.services().marketplace.cancel_device_flow(Some(flow.flow_id)).await.unwrap();
        }
        assert!(fresh.services().marketplace.resume_device_flow().await.unwrap().is_none());
        assert!(!pending_path.exists());
        drop(fresh);
        assert!(backend(&root, &origin).services().marketplace.resume_device_flow().await.unwrap().is_none());
        server.await.unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
