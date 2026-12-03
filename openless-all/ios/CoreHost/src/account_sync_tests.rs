use super::account_sync::AccountSync;
use super::credentials::{IosCredentialStore, MemoryVault, VaultStorage};
use super::*;
use openless_core::cloud_sync_e2ee::{
    AuthState, EncryptedSyncConfig, EncryptedSyncEvent, EncryptedSyncRestoreEvent,
    EncryptedSyncStatus, KeyState, SyncState, DEFAULT_SYNC_SERVICE_ORIGIN,
};
use openless_core::cloud_sync_e2ee_documents::SyncScope;
use openless_core::credentials::{
    CredentialKey, CredentialNamespace, SecretValue, SyncChannel, SyncCredentialRecord,
    SyncCredentials, SyncNamespace, SyncSecretAccount,
};
use openless_core::{MarketplaceConfig, MARKETPLACE_GITHUB_TOKEN_ACCOUNT};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    net::TcpListener,
    thread,
};

struct ReplyFixture {
    path: &'static str,
    body: Value,
    status: &'static str,
    headers: Vec<(&'static str, &'static str)>,
    delay: Duration,
}
fn response(path: &'static str, body: Value) -> ReplyFixture {
    ReplyFixture {
        path,
        body,
        status: "200 OK",
        headers: Vec::new(),
        delay: Duration::ZERO,
    }
}
fn device(url: &str) -> ReplyFixture {
    response(
        "/device",
        json!({"device_code":"private-device-code", "user_code":"ABCD-EFGH",
        "verification_uri":url,"expires_in":600,"interval":1}),
    )
}
fn authorized() -> Vec<ReplyFixture> {
    vec![
        device("https://github.com/login/device"),
        response("/token", json!({"access_token":"private-oauth-token"})),
        response("/user", json!({"login":"FixtureUser","id":12345})),
    ]
}
struct Server {
    origin: String,
    stop: Arc<AtomicBool>,
    count: Arc<AtomicU64>,
    replies: Arc<Mutex<VecDeque<ReplyFixture>>>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(replies: Vec<ReplyFixture>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicU64::new(0));
        let replies = Arc::new(Mutex::new(VecDeque::from(replies)));
        let (stopped, requests, responses) = (stop.clone(), count.clone(), replies.clone());
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(_) => panic!("fixture accept failed"),
                };
                // Darwin can inherit the listener's nonblocking flag.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                loop {
                    let mut chunk = [0; 2048];
                    let n = stream.read(&mut chunk).unwrap();
                    assert!(n > 0, "fixture request incomplete");
                    bytes.extend_from_slice(&chunk[..n]);
                    assert!(bytes.len() <= 16384);
                    if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..end]);
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if bytes.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                let reply = responses
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected network request");
                let head = String::from_utf8_lossy(&bytes);
                // Do not include request bodies/Authorization in assertion output.
                assert!(
                    head.lines().next().unwrap().split_whitespace().nth(1) == Some(reply.path),
                    "unexpected request path"
                );
                requests.fetch_add(1, Ordering::Release);
                thread::sleep(reply.delay);
                let body = reply.body.to_string();
                let mut extra_headers = String::new();
                for (name, value) in &reply.headers {
                    extra_headers.push_str(&format!("{name}: {value}\r\n"));
                }
                stream.write_all(format!("HTTP/1.1 {}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", reply.status, extra_headers, body.len()).as_bytes()).unwrap();
            }
        });
        Self {
            origin,
            stop,
            count,
            replies,
            thread: Some(thread),
        }
    }
    fn assert_complete(&self) {
        assert!(
            self.replies.lock().unwrap().is_empty(),
            "fixture replies not consumed"
        );
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let result = self.thread.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn backend(
    dir: &std::path::Path,
    server: &Server,
    storage: Arc<MemoryVault>,
) -> (Arc<OpenLessBackend>, Arc<dyn CredentialStore>) {
    let credentials: Arc<dyn CredentialStore> =
        Arc::new(IosCredentialStore::open(storage).unwrap());
    let mut deps = BackendDependencies::unsupported();
    deps.credential_store = credentials.clone();
    let mut config = MarketplaceConfig::new(&server.origin)
        .unwrap()
        .with_encrypted_sync(EncryptedSyncConfig {
            service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
        });
    config.github_device_code_url = format!("{}/device", server.origin).parse().unwrap();
    config.github_access_token_url = format!("{}/token", server.origin).parse().unwrap();
    config.github_user_url = format!("{}/user", server.origin).parse().unwrap();
    deps.marketplace_config = Some(config);
    let backend = Arc::new(
        OpenLessBackend::new(
            BackendConfig {
                data_dir: dir.into(),
                ..Default::default()
            },
            deps,
        )
        .unwrap(),
    );
    (backend, credentials)
}
fn token_key() -> CredentialKey {
    CredentialKey::new(
        CredentialNamespace::Marketplace,
        None,
        MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
    )
    .unwrap()
}
fn poll(id: &Value) -> Value {
    json!({"command":"pollSignIn","authorizationSessionID":id})
}
fn cancel(id: &Value) -> Value {
    json!({"command":"cancelSignIn","authorizationSessionID":id})
}

#[test]
fn account_sync_cold_start_persists_verified_login_online_offline_and_signout_preserves_local_data() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut replies = authorized();
        // 1st cold restart: online lightweight verification returns user identity.
        replies.push(response("/user", json!({"login":"FixtureUser","id":12345})));
        // 2nd cold restart: transient upstream error -> falls back to Keychain cached profile.
        let mut offline_503 = response("/user", json!({"error":"temporarily_unavailable"}));
        offline_503.status = "503 Service Unavailable";
        replies.push(offline_503);
        // Replaced token -> transient upstream error -> MUST NOT inherit cached login.
        let mut replaced_503 = response("/user", json!({"error":"temporarily_unavailable"}));
        replaced_503.status = "503 Service Unavailable";
        replies.push(replaced_503);

        let server = Server::new(replies);
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(MemoryVault::default());
        let (backend_ref, credentials) = backend(dir.path(), &server, storage.clone());
        backend_ref
            .add_vocabulary("ConfirmedFixture".into(), Some("manual".into()))
            .unwrap();
        let record = serde_json::from_value(json!({
            "id": Uuid::new_v4(),
            "createdAt": "2099-01-01T00:00:00Z",
            "rawTranscript": "local history",
            "finalText": "local history",
            "mode": "raw",
            "insertStatus": "notRequested",
            "durationMs": 1000
        }))
        .unwrap();
        backend_ref.append_history(record, 0, Some(200)).unwrap();
        let before = (
            serde_json::to_value(backend_ref.list_vocabulary().unwrap()).unwrap(),
            serde_json::to_value(backend_ref.list_history().unwrap()).unwrap(),
        );
        let provider =
            CredentialKey::new(CredentialNamespace::Llm, Some("custom".into()), "api_key").unwrap();
        credentials
            .write(provider.clone(), SecretValue::new("local-provider-secret"))
            .await
            .unwrap();

        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials.clone());
        let state = bridge.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(state["schemaVersion"], 2);
        assert_eq!(state["authState"], "signed_out");
        assert_eq!(state["sync"]["available"], true);
        assert_eq!(
            state["sync"]["e2ee"]["serviceOrigin"],
            DEFAULT_SYNC_SERVICE_ORIGIN
        );
        assert_eq!(server.count.load(Ordering::Acquire), 0);

        let flow = bridge.execute(json!({"command":"beginSignIn"})).await.unwrap();
        assert_eq!(flow["verificationURL"], "https://github.com/login/device");
        assert_eq!(flow["expiresIn"], 600);
        assert_eq!(flow["interval"], 1);
        let authorized_res = bridge
            .execute(poll(&flow["authorizationSessionID"]))
            .await
            .unwrap();
        assert_eq!(authorized_res["state"]["schemaVersion"], 2);
        assert_eq!(authorized_res["state"]["authState"], "signed_in");
        assert_eq!(
            authorized_res["state"]["identityState"],
            "verified_login_only"
        );
        assert_eq!(
            authorized_res["state"]["account"],
            json!({"githubID": null, "login": "FixtureUser"})
        );
        assert_eq!(authorized_res["state"]["sync"]["available"], true);
        assert!(!authorized_res.to_string().contains("private-"));

        // Cold restart #1 (online): fresh AccountSync instance + reopened Keychain verifies identity.
        let reopened1: Arc<dyn CredentialStore> =
            Arc::new(IosCredentialStore::open(storage.clone()).unwrap());
        assert!(reopened1.read(token_key()).await.unwrap().is_some());
        let cold_online = AccountSync::with_backend(backend_ref.clone(), reopened1);
        let state = cold_online.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(state["authState"], "signed_in");
        assert_eq!(state["identityState"], "verified_identity");
        assert_eq!(
            state["account"],
            json!({"githubID": 12345, "login": "FixtureUser"})
        );

        // Cold restart #2 (offline/503): fresh AccountSync falls back to cached_offline profile.
        let reopened2: Arc<dyn CredentialStore> =
            Arc::new(IosCredentialStore::open(storage.clone()).unwrap());
        let cold_offline = AccountSync::with_backend(backend_ref.clone(), reopened2);
        let state = cold_offline.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(state["authState"], "signed_in");
        assert_eq!(state["identityState"], "cached_offline");
        assert_eq!(
            state["account"],
            json!({"githubID": 12345, "login": "FixtureUser"})
        );

        // A replaced token must never inherit the previous login label.
        credentials
            .write(token_key(), SecretValue::new("other-account-token"))
            .await
            .unwrap();
        let state = bridge.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(state["authState"], "unverified");
        assert!(state["account"].is_null());

        // Sign out clears GitHub token and E2EE session without deleting local domain data.
        let signed_out = bridge.execute(json!({"command":"signOut"})).await.unwrap();
        assert_eq!(signed_out["authState"], "signed_out");
        assert!(credentials.read(token_key()).await.unwrap().is_none());
        assert!(IosCredentialStore::open(storage)
            .unwrap()
            .read(token_key())
            .await
            .unwrap()
            .is_none());
        assert!(credentials.read(provider).await.unwrap().is_some());
        assert_eq!(
            before.0,
            serde_json::to_value(backend_ref.list_vocabulary().unwrap()).unwrap()
        );
        assert_eq!(
            before.1,
            serde_json::to_value(backend_ref.list_history().unwrap()).unwrap()
        );
        assert!(backend_ref.cloud_sync_e2ee_status().is_ok());
        assert_eq!(server.count.load(Ordering::Acquire), 6);
        server.assert_complete();
    });
}

#[test]
fn account_sync_revoked_token_on_cold_start_clears_auth_to_signed_out() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut replies = authorized();
        let mut revoked = response("/user", json!({"message":"Bad credentials"}));
        revoked.status = "401 Unauthorized";
        replies.push(revoked);

        let server = Server::new(replies);
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(MemoryVault::default());
        let (backend_ref, credentials) = backend(dir.path(), &server, storage.clone());
        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials.clone());
        let flow = bridge.execute(json!({"command":"beginSignIn"})).await.unwrap();
        bridge
            .execute(poll(&flow["authorizationSessionID"]))
            .await
            .unwrap();

        let reopened: Arc<dyn CredentialStore> =
            Arc::new(IosCredentialStore::open(storage.clone()).unwrap());
        let cold = AccountSync::with_backend(backend_ref.clone(), reopened);
        let state = cold.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(state["authState"], "signed_out");
        assert!(state["account"].is_null());
        assert!(IosCredentialStore::open(storage)
            .unwrap()
            .read(token_key())
            .await
            .unwrap()
            .is_none());
        server.assert_complete();
    });
}

#[test]
fn account_sync_e2ee_command_validation_and_routing() {
    let runtime = runtime();
    runtime.block_on(async {
        let server = Server::new(vec![]);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials);

        // Status reports E2EE enabled on the official origin.
        let status = bridge.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(status["schemaVersion"], 2);
        assert_eq!(status["sync"]["available"], true);
        assert_eq!(
            status["sync"]["e2ee"]["serviceOrigin"],
            DEFAULT_SYNC_SERVICE_ORIGIN
        );
        assert_eq!(status["sync"]["customServerConfigured"], false);

        // Lock and setEnabled(false) route cleanly to Core E2EE without sync_scope_unavailable.
        let locked = bridge.execute(json!({"command":"lock"})).await.unwrap();
        assert_eq!(locked["sync"]["e2ee"]["keyState"], "locked");
        assert_eq!(locked["sync"]["keyRemembered"], false);
        let disabled = bridge
            .execute(json!({"command":"setEnabled","enabled":false}))
            .await
            .unwrap();
        assert_eq!(disabled["sync"]["e2ee"]["enabled"], false);

        // E2EE validation rules from Core are enforced and sanitized.
        let mismatch = bridge
            .execute(json!({
                "command": "create",
                "password": "StrongPassword123",
                "passwordConfirmation": "DifferentPassword123",
                "rememberKey": true,
                "observedRevision": "0"
            }))
            .await
            .unwrap_err();
        assert_eq!(mismatch.message, "password_confirmation_mismatch");

        let unconfirmed_delete = bridge
            .execute(json!({
                "command": "deleteRemote",
                "expectedVaultId": Uuid::new_v4().to_string(),
                "observedRevision": "1",
                "confirmed": false
            }))
            .await
            .unwrap_err();
        assert_eq!(unconfirmed_delete.message, "delete_confirmation_required");

        let sync_without_consent = bridge
            .execute(json!({"command":"syncNow"}))
            .await
            .unwrap_err();
        assert_eq!(sync_without_consent.message, "consent_required");

        let refresh_without_legacy = bridge
            .execute(json!({"command":"refreshMetadata"}))
            .await
            .unwrap_err();
        assert_eq!(refresh_without_legacy.message, "consent_required");

        let bad_server = bridge
            .execute(json!({
                "command": "configureServer",
                "origin": "http://insecure.example.com",
                "token": "tok-123"
            }))
            .await
            .unwrap_err();
        assert_eq!(bad_server.message, "invalid_response");

        let missing_token = bridge
            .execute(json!({
                "command": "configureServer",
                "origin": "https://sync.example.com/",
                "token": ""
            }))
            .await
            .unwrap_err();
        assert_eq!(missing_token.message, "unsupported_protocol");

        let configured = bridge
            .execute(json!({
                "command": "configureServer",
                "origin": "https://sync.example.com/",
                "token": "custom-sync-token"
            }))
            .await
            .unwrap();
        assert_eq!(configured["sync"]["customServerConfigured"], true);
        assert_eq!(
            configured["sync"]["e2ee"]["serviceOrigin"],
            "https://sync.example.com"
        );

        let cleared = bridge
            .execute(json!({
                "command": "configureServer",
                "origin": null,
                "token": ""
            }))
            .await
            .unwrap();
        assert_eq!(cleared["sync"]["customServerConfigured"], false);
        assert_eq!(
            cleared["sync"]["e2ee"]["serviceOrigin"],
            DEFAULT_SYNC_SERVICE_ORIGIN
        );

        // Malformed or unknown commands/fields fail closed with invalid_account_sync_request.
        for request in [
            json!({"command":"status","unexpected":"private-token"}),
            json!({"command":"unknown"}),
            json!({"command":"pollSignIn","authorizationSessionID":"private-token"}),
            json!({"command":"pollSignIn","authorizationSessionID":Uuid::nil().to_string()}),
            json!({"command":"applyRestore","previewId":"abc","mode":"bogus_mode"}),
            json!({"command":"unlock","password":"x","extraField":true}),
        ] {
            assert_eq!(
                bridge.execute(request).await.unwrap_err().message,
                "invalid_account_sync_request"
            );
        }

        assert_eq!(server.count.load(Ordering::Acquire), 0);
        assert!(backend_ref.cloud_sync_e2ee_status().is_ok());
    });
}

#[test]
fn account_sync_credential_store_adapter_roundtrips_sync_secrets_and_channels() {
    let runtime = runtime();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let storage = Arc::new(MemoryVault::default());
        let store = IosCredentialStore::open(storage.clone()).unwrap();
        store.bind_sync_gate(gate.clone()).unwrap();

        let account = SyncSecretAccount::new(format!(
            "cloud-sync.e2ee.local.{}",
            "a".repeat(64)
        ))
        .unwrap();
        assert!(store.read_sync_secret(account.clone()).await.unwrap().is_none());
        store
            .write_sync_secret(account.clone(), SecretValue::new("sealed-key-bytes"))
            .await
            .unwrap();
        assert_eq!(
            store
                .read_sync_secret(account.clone())
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("sealed-key-bytes".to_string())
        );

        let mut llm_accounts = BTreeMap::new();
        llm_accounts.insert("ark.api_key".into(), "sk-test-123".into());
        llm_accounts.insert("ark.endpoint".into(), "https://api.openai.com/v1".into());
        llm_accounts.insert("ark.model_id".into(), "gpt-4o-mini".into());
        let mut llm_config = BTreeMap::new();
        llm_config.insert("ark.endpoint".into(), "https://api.openai.com/v1".into());
        llm_config.insert("ark.model_id".into(), "gpt-4o-mini".into());

        let snapshot = SyncCredentials {
            channels: vec![SyncChannel {
                id: "openai-desktop-custom".into(),
                namespace: SyncNamespace::Llm,
                provider_type: "openai".into(),
                name: "Desktop OpenAI".into(),
                enabled: true,
                order: 0,
                active: true,
                configuration: llm_config,
            }],
            credentials: vec![SyncCredentialRecord {
                channel_id: "openai-desktop-custom".into(),
                namespace: SyncNamespace::Llm,
                accounts: llm_accounts,
            }],
        };

        let permit = gate.try_exclusive().unwrap();
        store
            .replace_sync_credentials(snapshot.clone(), &permit)
            .await
            .unwrap();
        let exported = store.export_sync_credentials(&permit).await.unwrap();
        assert_eq!(exported, snapshot);
        drop(permit);

        // Verify persistence across cold reopen of the underlying vault.
        let reopened = IosCredentialStore::open(storage).unwrap();
        let channels = reopened.list_channels(ChannelKind::Llm).await.unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].id, "openai-desktop-custom");
        assert_eq!(
            reopened.active_provider(ProviderSlot::Llm).await.unwrap(),
            "openai-desktop-custom"
        );
        assert_eq!(
            reopened
                .read(
                    CredentialKey::new(CredentialNamespace::Llm, None, "ark.api_key").unwrap()
                )
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("sk-test-123".to_string())
        );

        reopened.remove_sync_secret(account.clone()).await.unwrap();
        assert!(reopened.read_sync_secret(account).await.unwrap().is_none());
    });
}

#[test]
fn synced_active_asr_takes_precedence_over_retained_local_asr_with_the_same_order() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path()).unwrap();
        let store = IosCredentialStore::open(Arc::new(MemoryVault::default())).unwrap();
        store.bind_sync_gate(gate.clone()).unwrap();
        let channel = |id: &str, provider: &str, active| SyncChannel {
            id: id.into(), namespace: SyncNamespace::Asr, provider_type: provider.into(),
            name: id.into(), enabled: true, order: 0, active, configuration: BTreeMap::new(),
        };
        let snapshot = SyncCredentials {
            channels: vec![
                channel("a-local", "ios-sensevoice", false),
                channel("z-cloud", "openai-compatible", true),
            ],
            credentials: vec![
                SyncCredentialRecord { channel_id: "a-local".into(), namespace: SyncNamespace::Asr, accounts: BTreeMap::new() },
                SyncCredentialRecord { channel_id: "z-cloud".into(), namespace: SyncNamespace::Asr, accounts: BTreeMap::new() },
            ],
        };
        let permit = gate.try_exclusive().unwrap();
        store.replace_sync_credentials(snapshot.clone(), &permit).await.unwrap();
        let channels = store.list_channels(ChannelKind::Asr).await.unwrap();
        assert_eq!(channels[0].id, "z-cloud");
        assert_eq!(store.status(UserPreferences::default()).await.unwrap().active_asr_provider, "z-cloud");
        assert_eq!(store.export_sync_credentials(&permit).await.unwrap(), snapshot);
    });
}

#[test]
fn account_sync_cancellation_old_session_cannot_poll_or_cancel_new_flow() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut replies = vec![device("https://github.com/login/device")];
        replies.extend(authorized());
        let server = Server::new(replies);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        let bridge = AccountSync::with_backend(backend_ref, credentials);
        let old = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap()["authorizationSessionID"]
            .clone();
        let new = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap()["authorizationSessionID"]
            .clone();
        assert_ne!(old, new);
        bridge.execute(cancel(&old)).await.unwrap();
        assert_eq!(
            bridge.execute(poll(&old)).await.unwrap_err().message,
            "account_auth_session_stale"
        );
        assert_eq!(
            bridge.execute(poll(&new)).await.unwrap()["status"],
            "signed_in"
        );
        bridge.execute(json!({"command":"signOut"})).await.unwrap();
        assert_eq!(
            bridge.execute(poll(&new)).await.unwrap_err().message,
            "account_auth_session_stale"
        );
        server.assert_complete();
    });
}

#[test]
fn account_sync_rejects_untrusted_verification_url_and_redacts_oauth_error() {
    let runtime = runtime();
    runtime.block_on(async {
        let server = Server::new(vec![
            device("https://attacker.invalid/private-token"),
            device("https://github.com/login/device"),
            response("/token", json!({"error":"private-reflected-token"})),
        ]);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        let bridge = AccountSync::with_backend(backend_ref, credentials);
        assert_eq!(
            bridge
                .execute(json!({"command":"beginSignIn"}))
                .await
                .unwrap_err()
                .message,
            "invalid_account_auth_response"
        );
        let flow = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap();
        assert_eq!(
            bridge
                .execute(poll(&flow["authorizationSessionID"]))
                .await
                .unwrap_err()
                .message,
            "account_authorization_failed"
        );
        assert_eq!(
            bridge.execute(json!({"command":"status"})).await.unwrap()["authState"],
            "signed_out"
        );
        server.assert_complete();
    });
}

#[test]
fn account_sync_signout_serializes_after_inflight_poll_without_token_resurrection() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut replies = authorized();
        replies[2].delay = Duration::from_millis(100);
        let server = Server::new(replies);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        let bridge = Arc::new(AccountSync::with_backend(backend_ref, credentials.clone()));
        let flow = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap();
        let polling = {
            let bridge = bridge.clone();
            tokio::spawn(async move { bridge.execute(poll(&flow["authorizationSessionID"])).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while server.count.load(Ordering::Acquire) < 3 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
        let state = bridge.execute(json!({"command":"signOut"})).await.unwrap();
        assert_eq!(polling.await.unwrap().unwrap()["status"], "signed_in");
        assert_eq!(state["authState"], "signed_out");
        assert!(credentials.read(token_key()).await.unwrap().is_none());
        server.assert_complete();
    });
}

#[test]
fn account_sync_host_control_is_correlated_and_enables_e2ee_in_normal_mode() {
    use super::control_tests::{control, open_at, result};
    let dir = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(dir.path(), false, Arc::new(MemoryVault::default()));
    let state = result(control(
        handle,
        context,
        json!({"action":"accountSync","request":{"command":"status"}}),
    ));
    assert_eq!(state["schemaVersion"], 2);
    assert_eq!(state["authState"], "signed_out");
    assert_eq!(state["sync"]["available"], true);
    assert_eq!(state["sync"]["allowedDocuments"], json!([
        "stylePacks", "dictionary", "vocabularyPresets", "corrections",
        "channels", "providerCredentials", "history", "activity",
    ]));
    assert_eq!(
        state["sync"]["e2ee"]["serviceOrigin"],
        DEFAULT_SYNC_SERVICE_ORIGIN
    );
    let sync_attempt = control(
        handle,
        context,
        json!({"action":"accountSync","request":{"command":"syncNow"}}),
    );
    assert_eq!(sync_attempt["ok"], false);
    assert_eq!(sync_attempt["message"], "consent_required");
    let invalid = control(
        handle,
        context,
        json!({"action":"accountSync","request":{"command":"unlock","password":"private-password","unexpected":true}}),
    );
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["message"], "invalid_account_sync_request");
    assert!(host(handle)
        .unwrap()
        .backend
        .cloud_sync_e2ee_status()
        .is_ok());
    ol_ios_destroy(handle);
}

#[test]
fn account_sync_current_cancel_and_failed_authorization_preserve_existing_token_and_dictionary() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut rejected = response("/token", json!({"error":"private-upstream-body"}));
        rejected.status = "401 Unauthorized";
        let mut offline_user = response("/user", json!({"error":"temporarily_unavailable"}));
        offline_user.status = "503 Service Unavailable";
        let server = Server::new(vec![
            device("https://github.com/login/device"),
            device("https://github.com/login/device"),
            rejected,
            offline_user,
        ]);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        backend_ref
            .add_vocabulary("ExistingConfirmed".into(), None)
            .unwrap();
        credentials
            .write(token_key(), SecretValue::new("previous-account-token"))
            .await
            .unwrap();
        let words = serde_json::to_value(backend_ref.list_vocabulary().unwrap()).unwrap();
        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials.clone());
        let old = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap();
        bridge
            .execute(cancel(&old["authorizationSessionID"]))
            .await
            .unwrap();
        assert_eq!(
            bridge
                .execute(poll(&old["authorizationSessionID"]))
                .await
                .unwrap_err()
                .message,
            "account_auth_session_stale"
        );
        let new = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap();
        assert_eq!(
            bridge
                .execute(poll(&new["authorizationSessionID"]))
                .await
                .unwrap_err()
                .message,
            "account_authorization_failed"
        );
        assert_eq!(
            bridge.execute(json!({"command":"status"})).await.unwrap()["authState"],
            "unverified"
        );
        assert!(
            credentials.read(token_key()).await.unwrap()
                == Some(SecretValue::new("previous-account-token"))
        );
        assert_eq!(
            words,
            serde_json::to_value(backend_ref.list_vocabulary().unwrap()).unwrap()
        );
        server.assert_complete();
    });
}

#[test]
fn account_sync_cancel_serializes_with_inflight_poll_and_invalidates_later_polls() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut pending = response("/token", json!({"error":"authorization_pending"}));
        pending.delay = Duration::from_millis(100);
        let server = Server::new(vec![device("https://github.com/login/device"), pending]);
        let dir = tempfile::tempdir().unwrap();
        let (backend_ref, credentials) =
            backend(dir.path(), &server, Arc::new(MemoryVault::default()));
        let bridge = Arc::new(AccountSync::with_backend(backend_ref, credentials.clone()));
        let id = bridge
            .execute(json!({"command":"beginSignIn"}))
            .await
            .unwrap()["authorizationSessionID"]
            .clone();
        let polling = {
            let bridge = bridge.clone();
            let id = id.clone();
            tokio::spawn(async move { bridge.execute(poll(&id)).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while server.count.load(Ordering::Acquire) < 2 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
        bridge.execute(cancel(&id)).await.unwrap();
        assert_eq!(polling.await.unwrap().unwrap()["status"], "pending");
        assert_eq!(
            bridge.execute(poll(&id)).await.unwrap_err().message,
            "account_auth_session_stale"
        );
        assert!(credentials.read(token_key()).await.unwrap().is_none());
        server.assert_complete();
    });
}

fn scope_id_for(scope: &SyncScope) -> String {
    let bytes = serde_json::to_vec(&(
        "openless-local-documents-v1",
        &scope.service_origin,
        &scope.owner_github_id,
        &scope.vault_id,
        &scope.device_id,
    ))
    .unwrap();
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[test]
fn account_sync_interrupted_restore_recovers_on_host_recreation_and_exposes_corrupt_storage() {
    use super::control_tests::{control, open_at, result};
    let dir = tempfile::tempdir().unwrap();
    let storage = Arc::new(MemoryVault::default());

    // Initial Host creation initializes encrypted-sync gate and default state.
    let (handle1, _ctx1) = open_at(dir.path(), true, storage.clone());
    ol_ios_destroy(handle1);

    let scope = SyncScope {
        service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
        owner_github_id: "12345".into(),
        vault_id: Uuid::new_v4().to_string(),
        key_id: Uuid::new_v4().to_string(),
        device_id: Uuid::new_v4().to_string(),
    };
    let scope_id = scope_id_for(&scope);

    // Case 1: Interrupted restore BEFORE commit (pending_restore with journal_ready=false).
    {
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let permit = gate.try_exclusive().unwrap();
        permit
            .mark_restore_pending("op-before-commit", &scope_id, &scope)
            .unwrap();
        assert!(gate.recovery_required().unwrap());
    }
    let (handle2, ctx2) = open_at(dir.path(), true, storage.clone());
    let status2 = result(control(
        handle2,
        ctx2,
        json!({"action":"accountSync","request":{"command":"status"}}),
    ));
    assert_eq!(status2["sync"]["e2ee"]["recoveryRequired"], false);
    assert!(
        !openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap()
            .recovery_required()
            .unwrap()
    );
    ol_ios_destroy(handle2);

    // Case 2: Interrupted restore AFTER commit (completed_restores receipt left behind).
    {
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let permit = gate.try_exclusive().unwrap();
        permit
            .mark_restore_pending("op-after-commit", &scope_id, &scope)
            .unwrap();
        permit
            .mark_journal_ready("op-after-commit", &scope_id)
            .unwrap();
        permit
            .finish_restore("op-after-commit", &scope_id, true)
            .unwrap();
        assert!(!gate.registered_recovery_scopes().unwrap().is_empty());
    }
    let (handle3, ctx3) = open_at(dir.path(), true, storage.clone());
    let status3 = result(control(
        handle3,
        ctx3,
        json!({"action":"accountSync","request":{"command":"status"}}),
    ));
    assert_eq!(status3["sync"]["e2ee"]["recoveryRequired"], false);
    assert!(
        openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap()
            .registered_recovery_scopes()
            .unwrap()
            .is_empty()
    );
    ol_ios_destroy(handle3);

    // Case 3: Unrecoverable journal_ready=true with missing journal still opens Host cleanly.
    {
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let permit = gate.try_exclusive().unwrap();
        permit
            .mark_restore_pending("op-missing-journal", &scope_id, &scope)
            .unwrap();
        permit
            .mark_journal_ready("op-missing-journal", &scope_id)
            .unwrap();
    }
    let (handle4, ctx4) = open_at(dir.path(), true, storage);
    let status4 = result(control(
        handle4,
        ctx4,
        json!({"action":"accountSync","request":{"command":"status"}}),
    ));
    assert_eq!(status4["sync"]["e2ee"]["recoveryRequired"], true);
    assert_eq!(status4["sync"]["e2ee"]["syncState"], "recovery_required");
    ol_ios_destroy(handle4);

    // Case 4: Corrupt generation.json exposes fenced blocked_startup recoverable Host.
    let corrupt_dir = tempfile::tempdir().unwrap();
    let sync_dir = corrupt_dir.path().join("encrypted-sync");
    std::fs::create_dir_all(&sync_dir).unwrap();
    std::fs::write(sync_dir.join("generation.json"), b"{corrupt-json").unwrap();
    let (handle5, ctx5) = open_at(corrupt_dir.path(), false, Arc::new(MemoryVault::default()));
    let status5 = result(control(
        handle5,
        ctx5,
        json!({"action":"accountSync","request":{"command":"status"}}),
    ));
    assert_eq!(status5["schemaVersion"], 2);
    assert_eq!(status5["sync"]["e2ee"]["recoveryRequired"], true);
    assert_eq!(status5["sync"]["e2ee"]["syncState"], "recovery_required");
    assert_eq!(
        status5["sync"]["e2ee"]["lastError"]["code"],
        "local_storage_unavailable"
    );
    ol_ios_destroy(handle5);
}

#[test]
fn account_sync_desktop_omni_and_advanced_accounts_roundtrip_and_survive_selector_changes() {
    let runtime = runtime();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let storage = Arc::new(MemoryVault::default());
        let store = IosCredentialStore::open(storage.clone()).unwrap();
        store.bind_sync_gate(gate.clone()).unwrap();

        let mut volc_accounts = BTreeMap::new();
        volc_accounts.insert("volcengine.service".into(), "bigmodel".into());
        volc_accounts.insert("volcengine.auth_mode".into(), "api_key".into());
        volc_accounts.insert("volcengine.api_key".into(), "volc-secret-key".into());
        volc_accounts.insert("volcengine.resource_id".into(), "volc.bigasr.sauc.duration".into());

        let mut tencent_accounts = BTreeMap::new();
        tencent_accounts.insert("tencent_cloud.app_id".into(), "1250000001".into());
        tencent_accounts.insert("tencent_cloud.secret_id".into(), "tc-sid".into());
        tencent_accounts.insert("tencent_cloud.secret_key".into(), "tc-skey".into());

        let mut llm_accounts = BTreeMap::new();
        llm_accounts.insert("ark.api_key".into(), "sk-desktop-llm".into());
        llm_accounts.insert("ark.endpoint".into(), "https://api.openai.com/v1".into());
        llm_accounts.insert("ark.model_id".into(), "gpt-4.1-mini".into());
        llm_accounts.insert("ark.temperature".into(), "0.3".into());
        llm_accounts.insert("ark.extra_headers".into(), r#"{"x-trace":"1"}"#.into());
        let mut llm_config = BTreeMap::new();
        llm_config.insert("ark.endpoint".into(), "https://api.openai.com/v1".into());
        llm_config.insert("ark.model_id".into(), "gpt-4.1-mini".into());
        llm_config.insert("ark.temperature".into(), "0.3".into());

        let mut omni_active_accounts = BTreeMap::new();
        omni_active_accounts.insert("omni.api_key".into(), "omni-rt-key".into());
        omni_active_accounts.insert("omni.endpoint".into(), "https://api.openai.com/v1".into());
        omni_active_accounts.insert("omni.model".into(), "gpt-4o-realtime".into());
        omni_active_accounts.insert("omni.temperature".into(), "0.2".into());
        omni_active_accounts.insert("omni.extra_headers".into(), r#"{"x-omni":"true"}"#.into());
        let mut omni_active_config = BTreeMap::new();
        omni_active_config.insert("omni.endpoint".into(), "https://api.openai.com/v1".into());
        omni_active_config.insert("omni.model".into(), "gpt-4o-realtime".into());
        omni_active_config.insert("omni.temperature".into(), "0.2".into());

        let mut omni_disabled_accounts = BTreeMap::new();
        omni_disabled_accounts.insert("omni.api_key".into(), "omni-gemini-key".into());
        omni_disabled_accounts.insert("omni.model".into(), "gemini-2.5-flash".into());
        let mut omni_disabled_config = BTreeMap::new();
        omni_disabled_config.insert("omni.model".into(), "gemini-2.5-flash".into());

        let mut desktop_fixture = SyncCredentials {
            channels: vec![
                // Non-contiguous ASR ordering with disabled lower-order channel.
                SyncChannel {
                    id: "tencent-backup".into(),
                    namespace: SyncNamespace::Asr,
                    provider_type: "tencent_cloud".into(),
                    name: "备用腾讯云".into(),
                    enabled: false,
                    order: 1,
                    active: false,
                    configuration: BTreeMap::new(),
                },
                SyncChannel {
                    id: "volc-primary".into(),
                    namespace: SyncNamespace::Asr,
                    provider_type: "volcengine".into(),
                    name: "火山大模型 ASR".into(),
                    enabled: true,
                    order: 3,
                    active: true,
                    configuration: BTreeMap::new(),
                },
                SyncChannel {
                    id: "openai-desktop".into(),
                    namespace: SyncNamespace::Llm,
                    provider_type: "openai".into(),
                    name: "桌面润色".into(),
                    enabled: true,
                    order: 2,
                    active: true,
                    configuration: llm_config,
                },
                // Non-alphabetical Omni ordering with custom display names and a disabled inactive channel.
                SyncChannel {
                    id: "openai-realtime".into(),
                    namespace: SyncNamespace::Omni,
                    provider_type: "openai-realtime".into(),
                    name: "桌面实时通道".into(),
                    enabled: true,
                    order: 0,
                    active: true,
                    configuration: omni_active_config,
                },
                SyncChannel {
                    id: "gemini".into(),
                    namespace: SyncNamespace::Omni,
                    provider_type: "gemini".into(),
                    name: "备用 Gemini".into(),
                    enabled: false,
                    order: 5,
                    active: false,
                    configuration: omni_disabled_config,
                },
            ],
            credentials: vec![
                SyncCredentialRecord {
                    channel_id: "tencent-backup".into(),
                    namespace: SyncNamespace::Asr,
                    accounts: tencent_accounts,
                },
                SyncCredentialRecord {
                    channel_id: "volc-primary".into(),
                    namespace: SyncNamespace::Asr,
                    accounts: volc_accounts,
                },
                SyncCredentialRecord {
                    channel_id: "openai-desktop".into(),
                    namespace: SyncNamespace::Llm,
                    accounts: llm_accounts,
                },
                SyncCredentialRecord {
                    channel_id: "openai-realtime".into(),
                    namespace: SyncNamespace::Omni,
                    accounts: omni_active_accounts,
                },
                SyncCredentialRecord {
                    channel_id: "gemini".into(),
                    namespace: SyncNamespace::Omni,
                    accounts: omni_disabled_accounts,
                },
            ],
        };
        desktop_fixture
            .channels
            .sort_by(|a, b| (a.namespace, a.order, &a.id).cmp(&(b.namespace, b.order, &b.id)));
        desktop_fixture
            .credentials
            .sort_by(|a, b| (a.namespace, &a.channel_id).cmp(&(b.namespace, &b.channel_id)));

        let permit = gate.try_exclusive().unwrap();
        store
            .replace_sync_credentials(desktop_fixture.clone(), &permit)
            .await
            .unwrap();
        let exported = store.export_sync_credentials(&permit).await.unwrap();
        assert_eq!(exported, desktop_fixture);
        drop(permit);

        // Cold reopen retains exact metadata and advanced accounts.
        let reopened = IosCredentialStore::open(storage).unwrap();
        reopened.bind_sync_gate(gate.clone()).unwrap();
        assert_eq!(
            reopened.export_sync_credentials_readonly().await.unwrap(),
            desktop_fixture
        );

        // Local Omni selector change preserves display names and ordering of all Omni channels.
        reopened
            .set_active_provider(ProviderSlot::Omni, "gemini".into())
            .await
            .unwrap();
        let after_select = reopened.export_sync_credentials_readonly().await.unwrap();
        let omni: Vec<_> = after_select
            .channels
            .iter()
            .filter(|c| c.namespace == SyncNamespace::Omni)
            .collect();
        assert_eq!(omni.len(), 2);
        assert_eq!(omni[0].id, "openai-realtime");
        assert_eq!(omni[0].name, "桌面实时通道");
        assert_eq!(omni[0].order, 0);
        assert_eq!(omni[0].active, false);
        assert_eq!(omni[1].id, "gemini");
        assert_eq!(omni[1].name, "备用 Gemini");
        assert_eq!(omni[1].order, 5);
        assert_eq!(omni[1].enabled, true);
        assert_eq!(omni[1].active, true);
    });
}

#[test]
fn account_sync_atomic_vault_write_failure_leaves_zero_orphans_on_restart() {
    struct FailOnSaveVault {
        bytes: Mutex<Option<Vec<u8>>>,
        fail_save: AtomicBool,
    }
    impl VaultStorage for FailOnSaveVault {
        fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
            Ok(self.bytes.lock().unwrap().clone())
        }
        fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
            if self.fail_save.load(Ordering::Acquire) {
                return Err(error(
                    BackendErrorCode::Platform,
                    "injected keychain save failure",
                ));
            }
            *self.bytes.lock().unwrap() = Some(bytes.to_vec());
            Ok(())
        }
    }

    let runtime = runtime();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let gate = openless_core::cloud_sync_e2ee_store::gate::open_for_data_dir(dir.path())
            .unwrap();
        let storage = Arc::new(FailOnSaveVault {
            bytes: Mutex::new(None),
            fail_save: AtomicBool::new(false),
        });
        let store = IosCredentialStore::open(storage.clone()).unwrap();
        store.bind_sync_gate(gate.clone()).unwrap();

        // Seed unrelated Marketplace token, sync secret, and initial LLM snapshot.
        store
            .write(token_key(), SecretValue::new("keep-github-token"))
            .await
            .unwrap();
        let sync_secret = SyncSecretAccount::new(format!(
            "cloud-sync.e2ee.local.{}",
            "b".repeat(64)
        ))
        .unwrap();
        store
            .write_sync_secret(sync_secret.clone(), SecretValue::new("keep-sync-key"))
            .await
            .unwrap();

        let mut initial_accounts = BTreeMap::new();
        initial_accounts.insert("ark.api_key".into(), "initial-secret".into());
        let initial = SyncCredentials {
            channels: vec![SyncChannel {
                id: "initial-llm".into(),
                namespace: SyncNamespace::Llm,
                provider_type: "openai".into(),
                name: "Initial LLM".into(),
                enabled: true,
                order: 0,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                channel_id: "initial-llm".into(),
                namespace: SyncNamespace::Llm,
                accounts: initial_accounts,
            }],
        };
        let permit = gate.try_exclusive().unwrap();
        store
            .replace_sync_credentials(initial.clone(), &permit)
            .await
            .unwrap();

        // Inject Keychain write failure during replacement with a brand-new ASR channel.
        let mut new_asr = BTreeMap::new();
        new_asr.insert("asr.api_key".into(), "orphan-candidate-secret".into());
        let replacement = SyncCredentials {
            channels: vec![SyncChannel {
                id: "new-asr".into(),
                namespace: SyncNamespace::Asr,
                provider_type: "openai".into(),
                name: "New ASR".into(),
                enabled: true,
                order: 0,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                channel_id: "new-asr".into(),
                namespace: SyncNamespace::Asr,
                accounts: new_asr,
            }],
        };
        storage.fail_save.store(true, Ordering::Release);
        let err = store
            .replace_sync_credentials(replacement, &permit)
            .await
            .unwrap_err();
        assert_eq!(err.code, BackendErrorCode::Platform);
        drop(permit);

        // Both live instance and cold-reopened vault retain exact initial state with zero orphans.
        storage.fail_save.store(false, Ordering::Release);
        assert_eq!(
            store.export_sync_credentials_readonly().await.unwrap(),
            initial
        );
        let reopened = IosCredentialStore::open(storage).unwrap();
        assert_eq!(
            reopened.export_sync_credentials_readonly().await.unwrap(),
            initial
        );
        assert!(reopened
            .read(
                CredentialKey::new(
                    CredentialNamespace::Asr,
                    Some("new-asr".into()),
                    "asr.api_key"
                )
                .unwrap()
            )
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            reopened
                .read(token_key())
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("keep-github-token".to_string())
        );
        assert_eq!(
            reopened
                .read_sync_secret(sync_secret)
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("keep-sync-key".to_string())
        );
    });
}

#[test]
fn account_sync_403_rate_limit_and_offline_to_online_to_revoked_lifecycle() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut replies = authorized();
        let mut rate_limited_403 = response("/user", json!({"message":"API rate limit exceeded"}));
        rate_limited_403.status = "403 Forbidden";
        rate_limited_403.headers = vec![("X-RateLimit-Remaining", "0")];
        replies.push(rate_limited_403);

        let mut policy_403 = response("/user", json!({"message":"Resource not accessible"}));
        policy_403.status = "403 Forbidden";
        replies.push(policy_403);

        replies.push(response("/user", json!({"login":"FixtureUser","id":777})));

        let mut revoked_401 = response("/user", json!({"message":"Bad credentials"}));
        revoked_401.status = "401 Unauthorized";
        replies.push(revoked_401);

        let server = Server::new(replies);
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(MemoryVault::default());
        let (backend_ref, credentials) = backend(dir.path(), &server, storage.clone());
        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials);
        let flow = bridge.execute(json!({"command":"beginSignIn"})).await.unwrap();
        bridge
            .execute(poll(&flow["authorizationSessionID"]))
            .await
            .unwrap();

        // Cold restart #1: 403 rate-limit MUST NOT delete token; falls back to cached_offline.
        let reopened1: Arc<dyn CredentialStore> =
            Arc::new(IosCredentialStore::open(storage.clone()).unwrap());
        let cold1 = AccountSync::with_backend(backend_ref.clone(), reopened1.clone());
        let s1 = cold1.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(s1["authState"], "signed_in");
        assert_eq!(s1["identityState"], "cached_offline");
        assert!(reopened1.read(token_key()).await.unwrap().is_some());

        // Refresh on the SAME instance revalidates because freshness is CachedOffline.
        // Plain 403 policy error STILL preserves token and stays cached_offline.
        let s2 = cold1.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(s2["authState"], "signed_in");
        assert_eq!(s2["identityState"], "cached_offline");
        assert!(reopened1.read(token_key()).await.unwrap().is_some());

        // Next refresh succeeds online -> upgrades to verified_identity.
        let s3 = cold1.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(s3["authState"], "signed_in");
        assert_eq!(s3["identityState"], "verified_identity");
        assert_eq!(
            s3["account"],
            json!({"githubID": 777, "login": "FixtureUser"})
        );

        // Subsequent status on already OnlineVerified instance does not re-hit /user.
        let s4 = cold1.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(s4["identityState"], "verified_identity");

        // Cold restart #2: confirmed 401 revokes token cleanly.
        let reopened2: Arc<dyn CredentialStore> =
            Arc::new(IosCredentialStore::open(storage.clone()).unwrap());
        let cold2 = AccountSync::with_backend(backend_ref, reopened2);
        let s5 = cold2.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(s5["authState"], "signed_out");
        assert!(IosCredentialStore::open(storage)
            .unwrap()
            .read(token_key())
            .await
            .unwrap()
            .is_none());
        server.assert_complete();
    });
}

#[test]
fn account_sync_pre_v15_keychain_and_shared_github_identity_error_classification() {
    let runtime = runtime();
    runtime.block_on(async {
        let mut offline_503_status = response("/user", json!({"error":"down"}));
        offline_503_status.status = "503 Service Unavailable";
        let mut offline_503_direct = response("/user", json!({"error":"down"}));
        offline_503_direct.status = "503 Service Unavailable";
        let mut rate_limit_403 = response("/user", json!({"message":"rate limited"}));
        rate_limit_403.status = "403 Forbidden";
        rate_limit_403.headers = vec![("X-RateLimit-Remaining", "0")];
        let mut policy_403 = response("/user", json!({"message":"forbidden"}));
        policy_403.status = "403 Forbidden";
        let online_200 = response("/user", json!({"login":"LegacyUser","id":4242}));

        let server = Server::new(vec![
            offline_503_status,
            offline_503_direct,
            rate_limit_403,
            policy_403,
            online_200,
        ]);
        let dir = tempfile::tempdir().unwrap();
        // Pre-v15 Keychain item: no omni_channels, no synced_orders, no github.verified_profile.
        let legacy_json = json!({
            "metadata": {
                "channels": {},
                "activeProviders": {},
                "revision": 0
            },
            "values": [
                [
                    {"namespace": "marketplace", "account": MARKETPLACE_GITHUB_TOKEN_ACCOUNT},
                    "legacy-pre-v15-token"
                ]
            ]
        });
        let storage = Arc::new(MemoryVault(Mutex::new(Some(
            serde_json::to_vec(&legacy_json).unwrap(),
        ))));
        let (backend_ref, credentials) = backend(dir.path(), &server, storage);
        let bridge = AccountSync::with_backend(backend_ref.clone(), credentials.clone());

        // Offline pre-v15 token stays unverified and preserves token.
        let offline = bridge.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(offline["authState"], "unverified");
        assert!(offline["account"].is_null());
        assert_eq!(
            credentials
                .read(token_key())
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("legacy-pre-v15-token".to_string())
        );

        // Shared GitHub identity verifier classifies 503/403 non-destructively (Provider, never PermissionDenied).
        let err_503 = backend_ref
            .services()
            .marketplace
            .verify_github_identity()
            .await
            .unwrap_err();
        assert_eq!(err_503.code, BackendErrorCode::Provider);
        assert_eq!(err_503.message, "github_identity_upstream_error");

        let err_rate = backend_ref
            .services()
            .marketplace
            .verify_github_identity()
            .await
            .unwrap_err();
        assert_eq!(err_rate.code, BackendErrorCode::Provider);
        assert_eq!(err_rate.message, "github_identity_rate_limited");

        let err_forbidden = backend_ref
            .services()
            .marketplace
            .verify_github_identity()
            .await
            .unwrap_err();
        assert_eq!(err_forbidden.code, BackendErrorCode::Provider);
        assert_eq!(err_forbidden.message, "github_identity_forbidden");

        // Online check upgrades legacy token to verified_identity cleanly.
        let online = bridge.execute(json!({"command":"status"})).await.unwrap();
        assert_eq!(online["authState"], "signed_in");
        assert_eq!(online["identityState"], "verified_identity");
        assert_eq!(
            online["account"],
            json!({"githubID": 4242, "login": "LegacyUser"})
        );
        server.assert_complete();
    });
}

#[test]
fn account_sync_forwards_sanitized_sync_events_and_custom_sign_out_preserves_github() {
    use super::control_tests::open_at;
    use super::tests::next;
    use openless_core::events::BackendEventKind;

    // Part 1: Host forwards sanitized sessionless sync state & restore completion events.
    let event_dir = tempfile::tempdir().unwrap();
    let (handle, context) = open_at(event_dir.path(), true, Arc::new(MemoryVault::default()));
    let owner = host(handle).unwrap();
    let status = EncryptedSyncStatus {
        sequence: "1".into(),
        enabled: true,
        auth_state: AuthState::SignedIn,
        key_state: KeyState::Unlocked,
        sync_state: SyncState::Conflict,
        account: None,
        vault_id: Some("secret-vault-id".into()),
        key_id: None,
        local_generation: "1".into(),
        last_synced_local_generation: None,
        remote_revision: None,
        last_successful_sync_at: None,
        pending_operation_id: None,
        last_error: None,
        recovery_required: false,
        key_remembered: false,
        has_cloud_snapshot: Some(true),
        task_id: None,
        service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
        consent_version: None,
        backup_retention_days: None,
    };
    owner.backend.event_publisher().publish(
        None,
        BackendEventKind::CloudSyncStateChanged(EncryptedSyncEvent {
            sequence: "1".into(),
            service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            account_id: Some("999".into()),
            vault_id: Some("secret-vault-id".into()),
            task_id: None,
            status,
        }),
    );
    owner.backend.event_publisher().publish(
        None,
        BackendEventKind::CloudSyncRestoreCompleted(EncryptedSyncRestoreEvent {
            sequence: "2".into(),
            service_origin: DEFAULT_SYNC_SERVICE_ORIGIN.into(),
            account_id: "999".into(),
            vault_id: "secret-vault-id".into(),
            task_id: None,
            local_generation: "2".into(),
            ui_preferences: BTreeMap::new(),
        }),
    );

    let ev1 = next(context);
    assert_eq!(ev1["kind"], "syncStateChanged");
    assert_eq!(ev1["event"], "syncStateChanged");
    assert_eq!(ev1["reason"], "conflict");
    assert!(!ev1.to_string().contains("secret-vault-id"));

    let ev2 = next(context);
    assert_eq!(ev2["kind"], "syncRestoreCommitted");
    assert_eq!(ev2["event"], "syncRestoreCommitted");
    assert_eq!(ev2["reason"], "restore_committed");
    assert!(!ev2.to_string().contains("secret-vault-id"));
    ol_ios_destroy(handle);

    // Part 2: signOutSync clears custom sync token while preserving a separate GitHub token.
    let runtime = runtime();
    runtime.block_on(async {
        let server = Server::new(vec![response(
            "/user",
            json!({"login":"SeparateGithub","id":8080}),
        )]);
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(MemoryVault::default());
        let (backend_ref, credentials) = backend(dir.path(), &server, storage.clone());
        credentials
            .write(token_key(), SecretValue::new("separate-github-token"))
            .await
            .unwrap();
        let bridge = AccountSync::with_backend(backend_ref, credentials.clone());

        let configured = bridge
            .execute(json!({
                "command": "configureServer",
                "origin": "https://sync.example.com",
                "token": "custom-sync-secret"
            }))
            .await
            .unwrap();
        assert_eq!(configured["sync"]["customServerConfigured"], true);
        assert_eq!(configured["authState"], "signed_in");
        assert_eq!(configured["account"]["login"], "SeparateGithub");

        let disconnected = bridge
            .execute(json!({"command": "signOutSync"}))
            .await
            .unwrap();
        assert_eq!(disconnected["sync"]["e2ee"]["authState"], "signed_out");
        assert_eq!(disconnected["authState"], "signed_in");
        assert_eq!(
            credentials
                .read(token_key())
                .await
                .unwrap()
                .map(|s| s.into_exposed()),
            Some("separate-github-token".to_string())
        );
        server.assert_complete();
    });
}
