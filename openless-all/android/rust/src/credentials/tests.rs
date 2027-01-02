use super::*;
use disk::{Crypto, Stage, AAD};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use zeroize::Zeroizing;

struct Pause {
    entered: std::sync::mpsc::Sender<()>,
    resume: Mutex<std::sync::mpsc::Receiver<()>>,
}
#[derive(Default)]
struct FakeCrypto {
    counter: AtomicU64,
    fail_seal: AtomicBool,
    fail_open: AtomicBool,
    fail_marker: AtomicBool,
    fail_verification: AtomicBool,
    pause_seal: Mutex<Option<Arc<Pause>>>,
    marks: AtomicU64,
}
impl Crypto for FakeCrypto {
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        assert!(aad == AAD || ((aad.starts_with(b"openless-e2ee-local-keystore\0v1\0cloud-sync.e2ee.") || aad.starts_with(b"openless-native-account\0v1\0github.")) && aad.ends_with(AAD)));
        if self.fail_seal.swap(false, Ordering::SeqCst) {
            return Err(failure());
        }
        if let Some(pause) = self.pause_seal.lock().unwrap().take() {
            pause.entered.send(()).unwrap();
            pause.resume.lock().unwrap().recv().unwrap();
        }
        let nonce = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let mut packet = vec![12];
        packet.extend(nonce.to_le_bytes());
        packet.extend([0x51; 4]);
        packet.extend(plaintext.iter().map(|b| b ^ 0xa7));
        packet.extend([0x39; 16]);
        if self.fail_verification.swap(false, Ordering::SeqCst) {
            *packet.last_mut().unwrap() = 0;
        }
        Ok(Zeroizing::new(packet))
    }
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        assert!(aad == AAD || ((aad.starts_with(b"openless-e2ee-local-keystore\0v1\0cloud-sync.e2ee.") || aad.starts_with(b"openless-native-account\0v1\0github.")) && aad.ends_with(AAD)));
        if self.fail_open.swap(false, Ordering::SeqCst) {
            return Err(failure());
        }
        if packet.first() != Some(&12)
            || packet.len() < 29
            || packet[packet.len() - 16..] != [0x39; 16]
        {
            return Err(failure());
        }
        Ok(Zeroizing::new(
            packet[13..packet.len() - 16]
                .iter()
                .map(|b| b ^ 0xa7)
                .collect(),
        ))
    }
    fn mark_migration_complete(&self) -> Result<(), BackendError> {
        if self.fail_marker.swap(false, Ordering::SeqCst) {
            return Err(failure());
        }
        self.marks.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
struct Fixture {
    host: Arc<crate::Host>,
    store: AndroidCredentials,
    crypto: Arc<FakeCrypto>,
    root: std::path::PathBuf,
}
impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "android-v2-credential-test-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(!root.exists());
        let crypto = Arc::new(FakeCrypto::default());
        let store = AndroidCredentials::with_crypto(&root, crypto.clone());
        let host = crate::build_with_credentials(root.clone(), Arc::new(store.clone())).unwrap();
        Self {
            host,
            store,
            crypto,
            root,
        }
    }
    fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        crate::dispatch(&self.host, command, args)
    }
    fn create(&self, kind: &str, provider: &str) -> String {
        self.call(
            "create_channel",
            json!({"kind":kind,"providerType":provider,"name":"Fixture"}),
        )
        .unwrap()
        .as_str()
        .unwrap()
        .into()
    }
    fn put(&self, id: &str, account: &str, value: &str) -> Result<Value, String> {
        self.call(
            "set_credential",
            json!({"provider":id,"account":account,"value":value}),
        )
    }
    fn read_root(&self) -> Value {
        self.store.storage.inspect(|root| Ok(root.clone())).unwrap()
    }
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.store.storage.disk.path).unwrap()
    }
}
#[test]
fn android_omni_uses_vault_selection_and_keeps_provider_credentials_separate() {
    let f = Fixture::new("omni-route");
    f.put("custom", "omni.endpoint", "https://omni.example.invalid/v1").unwrap();
    f.put("custom", "omni.model", "audio-model").unwrap();
    f.put("custom", "omni.api_key", "private-omni-key").unwrap();
    assert!(f.put("invented", "omni.model", "other").is_err());
    assert!(f.call("set_native_omni_provider", json!({"id":"invented"})).is_err());
    assert_eq!(f.call("set_native_omni_provider", json!({"id":"openai"})).unwrap()["activeOmniProvider"], "openai");
    assert!(f.call("list_provider_models", json!({"kind":"omni","id":"custom"})).is_err());
    let independent = f.call("get_native_channel_fields", json!({"kind":"omni","id":"openai"})).unwrap();
    assert_eq!(independent, json!({"endpoint":null,"model":null}));
    f.call("set_native_omni_provider", json!({"id":"custom"})).unwrap();
    let status = f.call("get_native_omni_status", json!({})).unwrap();
    assert_eq!(status["activeOmniProvider"], "custom");
    let fields = f.call("get_native_channel_fields", json!({"kind":"omni","id":"custom"})).unwrap();
    assert_eq!(fields, json!({"endpoint":"https://omni.example.invalid/v1","model":"audio-model"}));
    assert!(!f.bytes().windows(b"private-omni-key".len()).any(|b|b==b"private-omni-key"));
    let revision = f.call("get_settings_snapshot", json!({})).unwrap()["revision"].as_u64().unwrap();
    let reply = f.call("update_setting_fields", json!({"expectedRevision":revision,"edits":{"/pipelineMode":"multimodal","/multimodalPipelineEnabled":true}})).unwrap();
    assert_eq!(reply["preferences"]["pipelineMode"], "multimodal");
    assert_eq!(reply["preferences"]["multimodalPipelineEnabled"], true);
    assert_eq!(f.call("get_credentials", json!({})).unwrap()["pipelineMode"], "multimodal");
    assert!(f.call("update_setting_fields", json!({"expectedRevision":revision,"edits":{"/pipelineMode":"traditional"}})).is_err());
}

#[test]
fn configured_only_hides_presets_and_partial_channels_but_keeps_failed_and_disabled_channels() {
    let f = Fixture::new("configured-only");
    let query = || f.call("list_channels", json!({"kind":"llm","configuredOnly":true})).unwrap()["items"].clone();
    assert_eq!(query(), json!([]));
    let blank = f.create("llm", "openai");
    let local = f.create("llm", "lmstudio");
    f.put(&local, "ark.endpoint", "http://127.0.0.1:1234/v1").unwrap();
    assert_eq!(query().as_array().unwrap().len(), 1, "unready active channel stays visible");
    assert_eq!(query()[0]["id"], blank);
    let page = f.call("list_channels", json!({"kind":"llm","configuredOnly":true})).unwrap();
    assert_eq!(page["activeChannelId"], blank);
    assert_eq!(page["activeChannelReady"], false);
    f.put(&local, "ark.model_id", "local-model").unwrap();
    let rows = query();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["id"], blank);
    assert_eq!(rows[1]["id"], local);
    f.call("set_channel_enabled", json!({"kind":"llm","id":local,"enabled":false})).unwrap();
    f.host.runtime.block_on(f.host.backend.record_channel_test(ChannelKind::Llm, local.clone(), false, Some(1), Some("failed".into()))).unwrap();
    assert_eq!(query()[1]["id"], local);
    assert_eq!(query()[1]["lastTest"]["ok"], false);
    assert!(f.call("list_channels", json!({"kind":"llm"})).unwrap()["items"].as_array().unwrap().iter().any(|c| c["id"] == blank));
    assert!(!query().to_string().contains("local-model"));
    assert_eq!(f.call("get_native_omni_status", json!({})).unwrap()["configuredProviders"], json!([]));
    f.put("custom", "omni.endpoint", "http://127.0.0.1:1234/v1").unwrap();
    f.put("custom", "omni.model", "audio-model").unwrap();
    f.put("custom", "omni.api_key", "fixture-key").unwrap();
    assert_eq!(f.call("get_native_omni_status", json!({})).unwrap()["configuredProviders"], json!(["custom"]));
}

#[test]
fn channel_validation_uses_real_http_auth_and_records_success_and_failure() {
    use std::io::{Read, Write};
    for (status, ok) in [(200, true), (401, false)] {
        let f = Fixture::new("llm-http-test");
        let id = f.create("llm", "openai");
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        f.put(&id, "ark.endpoint", &format!("http://{}/v1", server.local_addr().unwrap())).unwrap();
        f.put(&id, "ark.model_id", "fixture-model").unwrap();
        f.put(&id, "ark.api_key", "fixture-private-token").unwrap();
        let worker = std::thread::spawn(move || {
            server.set_nonblocking(true).unwrap();
            let start = std::time::Instant::now();
            let mut stream = loop {
                match server.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed().as_secs() < 10 => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(e) => panic!("HTTP probe not received: {e}"),
                }
            };
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            while request.len() < 16384 && !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0]; stream.read_exact(&mut byte).unwrap(); request.push(byte[0]);
            }
            let headers = String::from_utf8(request).unwrap().to_ascii_lowercase();
            assert!(headers.contains("authorization: bearer fixture-private-token\r\n"));
            assert!(headers.starts_with("post /v1/chat/completions "));
            let length: usize = headers.lines().find_map(|line| line.strip_prefix("content-length: ")).unwrap().trim().parse().unwrap();
            let mut payload = vec![0; length];
            stream.read_exact(&mut payload).unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&payload).unwrap()["model"], "fixture-model");
            let body = if ok { "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n" } else { r#"{"error":{"message":"fixture-private-token"}}"# };
            let content_type = if ok { "text/event-stream" } else { "application/json" };
            write!(stream, "HTTP/1.1 {status} Test\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let result = f.call("validate_native_channel", json!({"kind":"llm","id":id})).unwrap();
        worker.join().unwrap();
        assert_eq!(result["ok"], ok);
        assert!(!result.to_string().contains("fixture-private-token"));
        let rows = f.call("list_channels", json!({"kind":"llm","configuredOnly":true})).unwrap();
        let row = rows["items"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(row["lastTest"]["ok"], ok);
        assert!(!row.to_string().contains("fixture-private-token"));
    }
}

#[test]
fn omni_remote_discovery_uses_saved_endpoint_and_native_vault_key() {
    use std::io::{Read, Write};
    let f = Fixture::new("omni-model-list");
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", server.local_addr().unwrap());
    f.put("custom", "omni.endpoint", &endpoint).unwrap();
    f.put("custom", "omni.api_key", "fixture-bearer").unwrap();
    f.call("set_native_omni_provider", json!({"id":"custom"})).unwrap();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut request = Vec::new();
        while request.len() < 8192 && !request.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap(); request.push(byte[0]);
        }
        let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /v1/models "));
        assert!(request.contains("authorization: bearer fixture-bearer\r\n"));
        let body = r#"{"data":[{"id":"remote-audio-fixture"}]}"#;
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    });
    let result = f.call("list_provider_models", json!({"kind":"omni","id":"custom"})).unwrap();
    assert_eq!(result, json!({"models":["remote-audio-fixture"]}));
    worker.join().unwrap();
}

#[test]
fn unavailable_sherpa_does_not_claim_install_or_activation() {
    if cfg!(all(target_os = "android", target_arch = "aarch64")) { return; }
    let f = Fixture::new("sherpa-unsupported");
    for command in super::super::local_models::COMMANDS {
        assert!(f.call(command, json!({"modelId":"sense-voice-small-zh"})).is_err());
    }
    let revision = f.call("get_settings_snapshot", json!({})).unwrap()["revision"].as_u64().unwrap();
    assert!(f.call("update_setting_fields", json!({"expectedRevision":revision,"edits":{"/localAsrFallbackEnabled":true}})).is_err());
}

#[test]
fn public_channel_endpoint_and_model_never_return_api_key() {
    let f = Fixture::new("public-channel");
    let id = f.create("llm", "custom");
    f.put(&id, "ark.endpoint", "https://example.invalid/v1").unwrap();
    f.put(&id, "ark.model_id", "fixture-model").unwrap();
    f.put(&id, "ark.api_key", "fixture-private-token").unwrap();
    let value = f.call("get_native_channel_fields", json!({"kind":"llm","id":id})).unwrap();
    assert_eq!(value, json!({"endpoint":"https://example.invalid/v1","model":"fixture-model"}));
    f.put(&id, "ark.endpoint", "https://example.invalid/v1?token=fixture-private-token").unwrap();
    let value = f.call("get_native_channel_fields", json!({"kind":"llm","id":id})).unwrap();
    assert!(value["endpoint"].is_null());
    assert!(!value.to_string().contains("fixture-private-token"));
}

#[test]
fn native_account_status_and_logout_use_oauth_credential_without_authenticating_sync() {
    let f = Fixture::new("native-account-authority");
    assert_eq!(f.call("get_native_account_status", json!({})).unwrap(), json!({"signedIn":false,"login":""}));
    let github = CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token").unwrap();
    f.host.runtime.block_on(f.store.write(github.clone(), SecretValue::new("private-oauth-token"))).unwrap();
    assert_eq!(f.call("cloud_sync_e2ee_status", json!({})).unwrap()["authState"], "signed_out");
    let account = f.call("get_native_account_status", json!({})).unwrap();
    assert_eq!(account["signedIn"], true);
    assert!(!account.to_string().contains("private-oauth-token"));
    f.call("sign_out_native_account", json!({})).unwrap();
    assert_eq!(f.call("get_native_account_status", json!({})).unwrap()["signedIn"], false);
    assert!(f.host.runtime.block_on(f.store.read(github)).unwrap().is_none());
    assert_eq!(f.call("cloud_sync_e2ee_status", json!({})).unwrap()["enabled"], false);
}

#[test]
fn github_and_custom_sync_tokens_survive_adapter_reopen_encrypted_and_not_generic_ipc() {
    let f = Fixture::new("account-secrets");
    let github = CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token").unwrap();
    let custom = CredentialKey::new(CredentialNamespace::Application, None,
        openless_core::credentials::CLOUD_SYNC_CUSTOM_TOKEN_ACCOUNT).unwrap();
    f.host.runtime.block_on(f.store.write(github.clone(), SecretValue::new("fixture-github-token"))).unwrap();
    assert_eq!(f.host.runtime.block_on(f.store.read(github.clone())).unwrap().unwrap().expose_secret(), "fixture-github-token");
    f.host.runtime.block_on(f.store.write(custom.clone(), SecretValue::new("fixture-custom-token"))).unwrap();
    let other = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    assert_eq!(f.host.runtime.block_on(other.read(github)).unwrap().unwrap().expose_secret(), "fixture-github-token");
    assert!(!f.bytes().windows(b"fixture-github-token".len()).any(|bytes| bytes == b"fixture-github-token"));
    assert_eq!(f.host.runtime.block_on(other.read(custom)).unwrap().unwrap().expose_secret(), "fixture-custom-token");
    assert!(!f.bytes().windows(b"fixture-custom-token".len()).any(|bytes| bytes == b"fixture-custom-token"));
    assert!(f.call("set_credential", json!({"account":"cloud_sync.custom_token","provider":"x", "value":"forbidden"})).is_err());
    assert!(f.call("set_credential", json!({"account":"github.oauth_token","provider":"x", "value":"forbidden"})).is_err());
    let status = f.call("cloud_sync_e2ee_status", json!({})).unwrap();
    assert!(!status.to_string().contains("fixture-custom-token"));
}

#[test]
fn pending_login_is_encrypted_restored_via_jni_without_device_code_and_cancelled_durably() {
    let f = Fixture::new("pending-login");
    let key = CredentialKey::new(CredentialNamespace::Application, None, "github.device_flow").unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let record = json!({"version":1,"client_id":openless_core::MarketplaceConfig::production().github_client_id,
        "device_endpoint":"https://github.com/login/device/code","token_endpoint":"https://github.com/login/oauth/access_token","user_endpoint":"https://api.github.com/user",
        "flow_id":"persisted-flow","device_code":"PRIVATE-DEVICE-CODE","user_code":"ABCD-EFGH","verification_uri":"https://github.com/login/device",
        "expires_at_ms":now+900000,"interval":5,"pending_token":null});
    f.host.runtime.block_on(f.store.write(key.clone(), SecretValue::new(record.to_string()))).unwrap();
    let path = f.root.join("pending-account-login.enc.json");
    assert!(!std::fs::read(&path).unwrap().windows(19).any(|w| w == b"PRIVATE-DEVICE-CODE"));
    let reply = f.call("restore_native_sign_in", json!({})).unwrap();
    assert_eq!(reply["authorizationSessionId"], "persisted-flow"); assert_eq!(reply["userCode"], "ABCD-EFGH");
    assert!(!reply.to_string().contains("PRIVATE-DEVICE-CODE")); assert!(!reply.to_string().contains("device_code"));
    f.call("cloud_sync_e2ee_cancel_sign_in", json!({"authorizationSessionId":"persisted-flow"})).unwrap();
    assert!(!path.exists()); assert!(f.call("restore_native_sign_in", json!({})).unwrap().is_null());
    let mut expired = record; expired["expires_at_ms"] = json!(1);
    f.host.runtime.block_on(f.store.write(key, SecretValue::new(expired.to_string()))).unwrap();
    assert!(f.call("restore_native_sign_in", json!({})).unwrap().is_null()); assert!(!path.exists());
}
#[test]
fn e2ee_keystore_bindings_are_persistent_bound_private_and_not_in_provider_exports() {
    use base64::Engine;
    let f = Fixture::new("sync-secrets");
    let account = SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
    let other = SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "b".repeat(64))).unwrap();
    let value = SecretValue::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([7u8; 32]));
    macro_rules! run { ($future:expr) => { f.host.runtime.block_on($future) }; }
    run!(f.store.write_sync_secret(account.clone(), value.clone())).unwrap();
    assert_eq!(run!(f.store.read_sync_secret(account.clone())).unwrap(), Some(value.clone()));
    assert!(run!(f.store.write_sync_secret(account.clone(), SecretValue::new("invalid"))).is_err());
    let changed = SecretValue::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([9u8; 32]));
    assert!(run!(f.store.write_sync_secret(account.clone(), changed)).is_err());
    let path = f.root.join("sync-secrets").join(format!("{}.json", account.as_str()));
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.windows(value.expose_secret().len()).any(|b| b == value.expose_secret().as_bytes()));
    std::fs::copy(&path, path.with_file_name(format!("{}.json", other.as_str()))).unwrap();
    assert!(run!(f.store.read_sync_secret(other.clone())).is_err());
    // The same backing encrypted store survives a new adapter (process-cache independence).
    let reopened = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    assert_eq!(run!(reopened.read_sync_secret(account.clone())).unwrap(), Some(value));
    run!(reopened.remove_sync_secret(account.clone())).unwrap();
    assert!(run!(reopened.read_sync_secret(account)).unwrap().is_none());
    assert!(f.crypto.marks.load(Ordering::SeqCst) == 0); // Never changes provider migration marker.
}
#[test]
fn sync_credential_restore_requires_exact_gate_and_preserves_unrelated_local_state() {
    let f = Fixture::new("sync-restore");
    let id = f.create("llm", "custom"); f.put(&id, "ark.api_key", "private-sync-key").unwrap();
    let snapshot = f.host.runtime.block_on(f.store.export_sync_credentials_readonly()).unwrap();
    assert!(snapshot.credentials.iter().any(|r| r.accounts.get("ark.api_key").is_some_and(|v| v == "private-sync-key")));
    let gate = f.store.storage.gate.lock().unwrap().clone().unwrap();
    let permit = gate.try_exclusive().unwrap();
    assert!(f.put(&id, "ark.api_key", "racing-write").is_err());
    f.host.runtime.block_on(f.store.replace_sync_credentials(snapshot.clone(), &permit)).unwrap();
    assert_eq!(f.host.runtime.block_on(f.store.export_sync_credentials(&permit)).unwrap(), snapshot);
    drop(permit);
    let other = Fixture::new("wrong-sync-gate");
    let other_gate = other.store.storage.gate.lock().unwrap().clone().unwrap();
    let wrong = other_gate.try_exclusive().unwrap();
    assert!(f.host.runtime.block_on(f.store.replace_sync_credentials(snapshot, &wrong)).is_err());
    drop(wrong);
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.host.runtime.block_on(self.host.backend.shutdown());
        if !std::thread::panicking() {
            assert!(self.root.is_absolute());
            assert_eq!(self.root.parent(), Some(std::env::temp_dir().as_path()));
            assert!(!self.root.is_symlink());
            assert!(self
                .root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("android-v2-credential-test-"));
            std::fs::remove_dir_all(&self.root).unwrap();
        }
    }
}
#[test]
fn core_v2_secret_write_remove_status_restart_and_no_ui_secret_read() {
    let f = Fixture::new("cycle");
    let id = f.create("llm", "openai");
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        false
    );
    let status = f
        .put(&id, "ark.api_key", "fixture-secret-never-export")
        .unwrap();
    assert_eq!(status["llmConfigured"], true);
    assert!(!String::from_utf8_lossy(&f.bytes()).contains("fixture-secret-never-export"));
    for value in [
        f.call("list_channels", json!({"kind":"llm"})).unwrap(),
        f.call("get_credentials", json!({})).unwrap(),
        f.call("get_backend_snapshot", json!({})).unwrap(),
    ] {
        assert!(!value.to_string().contains("fixture-secret-never-export"));
    }
    assert!(f
        .call(
            "read_credential",
            json!({"account":"ark.api_key","provider":id})
        )
        .is_err());
    let reopened = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    let secret = f
        .host
        .runtime
        .block_on(reopened.read(
            CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap(),
        ))
        .unwrap()
        .unwrap();
    assert_eq!(secret.expose_secret(), "fixture-secret-never-export");
    f.call(
        "remove_credential",
        json!({"account":"ark.api_key","provider":id}),
    )
    .unwrap();
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        false
    );
    assert!(f.crypto.marks.load(Ordering::SeqCst) >= 3);
}
#[test]
fn core_directory_crud_preserves_secrets_unknown_fields_and_test_metadata() {
    let f = Fixture::new("metadata");
    let one = f.create("llm", "openai");
    let two = f.create("llm", "deepseek");
    f.put(&one, "ark.api_key", "secret-one").unwrap();
    f.put(&two, "ark.api_key", "secret-two").unwrap();
    f.store
        .storage
        .mutate(|root| {
            root["futureNativeField"] = json!({"retain":true});
            root["providers"]["llm"][&one]["futurePerChannel"] = json!([1, 2, 3]);
            Ok(((), true))
        })
        .unwrap();
    f.call(
        "record_channel_test",
        json!({"kind":"llm","id":one,"ok":true,"latencyMs":123,"error":null}),
    )
    .unwrap();
    f.call(
        "rename_channel",
        json!({"kind":"llm","id":one,"name":"Renamed"}),
    )
    .unwrap();
    f.call("reorder_channels", json!({"kind":"llm","ids":[two,one]}))
        .unwrap();
    f.call(
        "set_channel_enabled",
        json!({"kind":"llm","id":one,"enabled":false}),
    )
    .unwrap();
    let root = f.read_root();
    assert_eq!(root["futureNativeField"]["retain"], true);
    assert_eq!(
        root["providers"]["llm"][&one]["futurePerChannel"],
        json!([1, 2, 3])
    );
    assert_eq!(root["providers"]["llm"][&one]["apiKey"], "secret-one");
    assert_eq!(root["providers"]["llm"][&two]["apiKey"], "secret-two");
    let rows = f.call("list_channels", json!({"kind":"llm"})).unwrap();
    let row = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == one)
        .unwrap();
    assert_eq!(row["name"], "Renamed");
    assert_eq!(row["enabled"], false);
    assert_eq!(row["lastTest"]["latencyMs"], 123);
    assert_eq!(
        f.call("delete_channel_if_blank", json!({"kind":"llm","id":one}))
            .unwrap(),
        false
    );
    f.call("delete_channel", json!({"kind":"llm","id":one}))
        .unwrap();
    assert!(f.read_root()["providers"]["llm"].get(&one).is_none());
    assert_eq!(
        f.read_root()["providers"]["llm"][&two]["apiKey"],
        "secret-two"
    );
}
#[test]
fn metadata_cas_rejects_stale_revision_without_overwriting_secrets() {
    let f = Fixture::new("metadata-cas");
    let id = f.create("llm", "openai");
    let mut stale = f.store.storage.inspect(metadata).unwrap();
    f.call("rename_channel", json!({"kind":"llm","id":id,"name":"New"}))
        .unwrap();
    f.put(&id, "ark.api_key", "new-secret").unwrap();
    let before = f.bytes();
    stale
        .apply_channel_mutation(
            ChannelMutation::Rename {
                kind: ChannelKind::Llm,
                id: id.clone(),
                name: "Stale".into(),
            },
            |_| false,
        )
        .unwrap();
    let error = f
        .host
        .runtime
        .block_on(f.store.storage.save_metadata(stale))
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert_eq!(f.bytes(), before);
    assert_eq!(
        f.read_root()["providers"]["llm"][&id]["apiKey"],
        "new-secret"
    );
}
#[test]
fn status_uses_real_provider_type_and_shared_multifield_rules() {
    let f = Fixture::new("status");
    let id = f.create("asr", "volcengine");
    assert_eq!(
        f.put(&id, "volcengine.app_key", "fixture-app").unwrap()["asrConfigured"],
        false
    );
    assert_eq!(
        f.put(&id, "volcengine.access_key", "fixture-access")
            .unwrap()["asrConfigured"],
        true
    );
    let local = f.create("asr", "sherpa-onnx-local");
    f.call(
        "set_channel_enabled",
        json!({"kind":"asr","id":id,"enabled":false}),
    )
    .unwrap();
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["asrConfigured"],
        false,
        "no fake local runtime readiness"
    );
    assert!(f
        .call("set_active_asr_provider", json!({"provider":local}))
        .is_err());
}
#[test]
fn seal_failure_and_preverification_fault_leave_old_image_and_gate_usable() {
    for stage in [None, Some(Stage::BeforeTemp), Some(Stage::AfterTempSync)] {
        let f = Fixture::new("precommit");
        let id = f.create("llm", "openai");
        f.put(&id, "ark.api_key", "old").unwrap();
        let before = f.bytes();
        if let Some(stage) = stage {
            *f.store.storage.disk.fault.lock().unwrap() = Some(stage)
        } else {
            f.crypto.fail_seal.store(true, Ordering::SeqCst)
        }
        assert!(f.put(&id, "ark.api_key", "new").is_err());
        assert_eq!(f.bytes(), before);
        assert!(!f.store.storage.disk.pending().exists());
        assert!(!f
            .store
            .storage
            .gate
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .recovery_required()
            .unwrap());
        f.put(&id, "ark.api_key", "retry").unwrap();
        assert_eq!(f.read_root()["providers"]["llm"][&id]["apiKey"], "retry");
    }
}
#[test]
fn uncertain_commit_retains_verified_candidate_and_core_gate_blocks_new_writes() {
    for stage in [
        Stage::AfterPendingSync,
        Stage::AfterMarker,
        Stage::AfterRename,
    ] {
        let f = Fixture::new("uncertain");
        let id = f.create("llm", "openai");
        f.put(&id, "ark.api_key", "old").unwrap();
        *f.store.storage.disk.fault.lock().unwrap() = Some(stage);
        let error = f.put(&id, "ark.api_key", "uncertain-new").unwrap_err();
        assert!(error.contains("uncertain"));
        assert!(f
            .store
            .storage
            .gate
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .recovery_required()
            .unwrap());
        let candidate = f.read_root();
        assert_eq!(
            candidate["providers"]["llm"][&id]["apiKey"],
            "uncertain-new"
        );
        assert!(f.put(&id, "ark.api_key", "must-not-write").is_err());
        assert_eq!(
            f.read_root()["providers"]["llm"][&id]["apiKey"],
            "uncertain-new"
        );
    }
}
#[test]
fn validated_pending_v2_is_read_only_then_promoted_under_mutation_permit() {
    let f = Fixture::new("pending");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "pending-value").unwrap();
    let latest = f.bytes();
    std::fs::write(f.store.storage.disk.pending(), &latest).unwrap();
    let before = f.bytes();
    let marks = f.crypto.marks.load(Ordering::SeqCst);
    assert_eq!(
        f.read_root()["providers"]["llm"][&id]["apiKey"],
        "pending-value"
    );
    assert_eq!(f.bytes(), before);
    assert!(f.store.storage.disk.pending().exists());
    assert_eq!(f.crypto.marks.load(Ordering::SeqCst), marks);
    f.call(
        "rename_channel",
        json!({"kind":"llm","id":id,"name":"Recovered"}),
    )
    .unwrap();
    assert!(!f.store.storage.disk.pending().exists());
    assert_eq!(
        f.read_root()["providers"]["llm"][&id]["apiKey"],
        "pending-value"
    );
}
#[test]
fn unknown_corrupt_legacy_locked_and_recovery_inputs_never_reset_user_vault() {
    for bytes in [
        b"".as_slice(),
        b"not-an-envelope",
        br#"{"format":"future-vault","version":3}"#,
        b"eyJ2ZXJzaW9uIjoxfQ==",
    ] {
        let f = Fixture::new("invalid");
        std::fs::write(&f.store.storage.disk.path, bytes).unwrap();
        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f
            .call(
                "create_channel",
                json!({"kind":"llm","providerType":"openai"})
            )
            .is_err());
        assert_eq!(f.bytes(), bytes);
        assert_eq!(f.crypto.marks.load(Ordering::SeqCst), 0);
    }
    let f = Fixture::new("locked");
    let id = f.create("llm", "openai");
    let before = f.bytes();
    f.crypto.fail_open.store(true, Ordering::SeqCst);
    assert!(f.put(&id, "ark.api_key", "do-not-reset").is_err());
    assert_eq!(f.bytes(), before);
    std::fs::write(
        f.store.storage.disk.path.with_extension("legacy.tmp"),
        b"legacy fixture",
    )
    .unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert_eq!(f.bytes(), before);
}
#[test]
fn invalid_namespace_headers_protocol_and_unbound_mutations_fail_without_secret_output() {
    let f = Fixture::new("validation");
    let id = f.create("llm", "openai");
    let before = f.bytes();
    for (account, value) in [
        ("ark.extra_headers", r#"{"Authorization":"fixture-secret"}"#),
        ("ark.temperature", "NaN"),
        ("ark.request_format", "invalid-fixture-secret"),
    ] {
        assert!(f.put(&id, account, value).is_err());
        assert_eq!(f.bytes(), before);
    }
    let key =
        CredentialKey::new(CredentialNamespace::Asr, Some(id.clone()), "ark.api_key").unwrap();
    assert!(f
        .host
        .runtime
        .block_on(f.store.write(key, SecretValue::new("wrong-namespace")))
        .is_err());
    assert_eq!(f.bytes(), before);
    let unbound = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    let key =
        CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap();
    assert!(f
        .host
        .runtime
        .block_on(unbound.write(key, SecretValue::new("unbound")))
        .is_err());
    assert_eq!(f.bytes(), before);
    assert!(f
        .call(
            "create_channel",
            json!({"kind":"llm","providerType":openless_core::siwc::PROVIDER_ID})
        )
        .is_err());
    assert_eq!(f.bytes(), before);
}
#[test]
fn concurrent_core_workers_do_not_lose_other_channel_fields_or_hold_preferences_gate() {
    let f = Fixture::new("concurrent");
    let id = f.create("llm", "openai");
    let gate = f.host.preferences_command_gate.lock().unwrap();
    std::thread::scope(|scope| {
        let mut workers = vec![];
        for (account, value) in [
            ("ark.api_key", "key"),
            ("ark.endpoint", "https://example.invalid/v1"),
            ("ark.model_id", "model"),
            ("ark.temperature", "0.7"),
        ] {
            let host = f.host.clone();
            let id = id.clone();
            workers.push(scope.spawn(move || {
                crate::dispatch(
                    &host,
                    "set_credential",
                    json!({"provider":id,"account":account,"value":value}),
                )
                .unwrap()
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    drop(gate);
    let root = f.read_root();
    let entry = &root["providers"]["llm"][&id];
    assert_eq!(entry["apiKey"], "key");
    assert_eq!(entry["baseURL"], "https://example.invalid/v1");
    assert_eq!(entry["model"], "model");
    assert_eq!(entry["temperature"], 0.7);
}

#[test]
fn verification_and_marker_failures_never_claim_a_successful_secret_commit() {
    let f = Fixture::new("verify");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "verified-old").unwrap();
    let before = f.bytes();
    f.crypto.fail_verification.store(true, Ordering::SeqCst);
    assert!(f.put(&id, "ark.api_key", "verification-must-fail").is_err());
    assert_eq!(f.bytes(), before);
    assert!(!f
        .store
        .storage
        .gate
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .recovery_required()
        .unwrap());
    f.crypto.fail_marker.store(true, Ordering::SeqCst);
    assert!(f
        .put(&id, "ark.api_key", "marker-uncertain")
        .unwrap_err()
        .contains("uncertain"));
    assert_eq!(f.bytes(), before);
    assert!(f.store.storage.disk.pending().exists());
    assert!(f
        .store
        .storage
        .gate
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .recovery_required()
        .unwrap());
}
#[test]
fn pending_candidate_cannot_overwrite_unknown_newer_main_image() {
    let f = Fixture::new("future-main");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "known-v2").unwrap();
    std::fs::write(f.store.storage.disk.pending(), f.bytes()).unwrap();
    let newer = br#"{"format":"future-vault","version":9,"payload":"must-remain"}"#;
    std::fs::write(&f.store.storage.disk.path, newer).unwrap();
    let markers = f.crypto.marks.load(Ordering::SeqCst);
    assert!(f
        .call(
            "rename_channel",
            json!({"kind":"llm","id":id,"name":"blocked"})
        )
        .is_err());
    assert_eq!(f.bytes(), newer);
    assert!(f.store.storage.disk.pending().exists());
    assert_eq!(f.crypto.marks.load(Ordering::SeqCst), markers);
}
#[test]
fn cancelling_future_keeps_worker_mutation_lease_until_persistence_finishes() {
    let f = Fixture::new("cancel-worker");
    let id = f.create("llm", "openai");
    let (entered_send, entered) = std::sync::mpsc::channel();
    let (resume, resume_receive) = std::sync::mpsc::channel();
    *f.crypto.pause_seal.lock().unwrap() = Some(Arc::new(Pause {
        entered: entered_send,
        resume: Mutex::new(resume_receive),
    }));
    let store = f.store.clone();
    let key =
        CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap();
    let future = f.host.runtime.spawn(async move {
        store
            .write(key, SecretValue::new("worker-owned-secret"))
            .await
    });
    entered
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    f.host.runtime.block_on(async {
        future.abort();
        assert!(future.await.unwrap_err().is_cancelled());
    });
    assert!(
        f.store.mutations.try_lock().is_err(),
        "the blocking worker, not cancelled caller, must own the lease"
    );
    resume.send(()).unwrap();
    let done = f.host.runtime.block_on(f.store.mutations.lock());
    drop(done);
    assert_eq!(
        f.read_root()["providers"]["llm"][&id]["apiKey"],
        "worker-owned-secret"
    );
    assert!(!f
        .store
        .storage
        .gate
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .recovery_required()
        .unwrap());
}
#[test]
fn delete_if_blank_cannot_erase_a_concurrent_successful_secret_write() {
    let f = Fixture::new("blank-race");
    for _ in 0..8 {
        let id = f
            .call(
                "create_channel",
                json!({"kind":"llm","providerType":"openai","name":""}),
            )
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        let start = Arc::new(std::sync::Barrier::new(2));
        let (write, deleted) = std::thread::scope(|scope| {
            let host = f.host.clone();
            let key = id.clone();
            let barrier = start.clone();
            let write = scope.spawn(move || {
                barrier.wait();
                crate::dispatch(
                    &host,
                    "set_credential",
                    json!({"provider":key,"account":"ark.api_key","value":"racing-secret"}),
                )
            });
            let host = f.host.clone();
            let key = id.clone();
            let delete = scope.spawn(move || {
                start.wait();
                crate::dispatch(
                    &host,
                    "delete_channel_if_blank",
                    json!({"kind":"llm","id":key}),
                )
            });
            (
                write.join().unwrap(),
                delete.join().unwrap().unwrap().as_bool().unwrap(),
            )
        });
        if write.is_ok() {
            assert!(!deleted);
            assert_eq!(
                f.read_root()["providers"]["llm"][&id]["apiKey"],
                "racing-secret"
            );
        }
        if deleted {
            assert!(write.is_err());
            assert!(f.read_root()["providers"]["llm"].get(&id).is_none());
        }
    }
}

#[test]
fn existing_siwc_channels_are_visible_but_unported_auth_mutations_are_rejected() {
    let f = Fixture::new("existing-siwc");
    f.create("llm", "openai");
    f.store.storage.mutate(|root|{root["providers"]["llm"]["siwc-existing"]=json!({"providerType":openless_core::siwc::PROVIDER_ID,"order":99,"enabled":false,"displayName":"Existing OAuth"});Ok(((),true))}).unwrap();
    let before = f.bytes();
    assert!(f
        .call("list_channels", json!({"kind":"llm"}))
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "siwc-existing"));
    for (command, args) in [
        ("delete_channel", json!({"kind":"llm","id":"siwc-existing"})),
        (
            "delete_channel_if_blank",
            json!({"kind":"llm","id":"siwc-existing"}),
        ),
        (
            "rename_channel",
            json!({"kind":"llm","id":"siwc-existing","name":"Not ported"}),
        ),
        (
            "set_channel_enabled",
            json!({"kind":"llm","id":"siwc-existing","enabled":true}),
        ),
    ] {
        assert!(f.call(command, args).is_err());
        assert_eq!(f.bytes(), before);
    }
}
#[test]
fn malformed_known_secret_metadata_is_not_silently_reported_unconfigured_or_overwritten() {
    for root in [
        json!({"version":2,"providers":"bad"}),
        json!({"version":2,"providers":{"llm":{"c":{"enabled":"yes","apiKey":"retained"}}}}),
        json!({"version":2,"providers":{"llm":{"c":{"apiKey":42}}}}),
        json!({"version":2,"providers":{"llm":{"c":{"extraHeaders":{"X-Key":false}}}}}),
    ] {
        let f = Fixture::new("bad-root");
        let mut changed = false;
        f.store
            .storage
            .disk
            .persist(root.to_string().as_bytes(), &mut changed)
            .unwrap();
        let before = f.bytes();
        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f.call("list_channels", json!({"kind":"llm"})).is_err());
        assert!(f
            .call(
                "create_channel",
                json!({"kind":"llm","providerType":"openai"})
            )
            .is_err());
        assert_eq!(f.bytes(), before);
    }
}

#[test]
fn realtime_options_survive_reopen_and_remain_scoped_to_omni() {
    let f = Fixture::new("realtime-options");
    let provider = "openai-realtime";
    f.put(provider, OMNI_REALTIME_OPTIONS_ACCOUNT, r#"{"authMode":"headers"}"#).unwrap();
    assert!(f.put(provider, OMNI_REALTIME_OPTIONS_ACCOUNT, r#"{"authMode":"invalid"}"#).is_err());
    let reopened = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    let key = CredentialKey::new(CredentialNamespace::Omni, Some(provider.into()), OMNI_REALTIME_OPTIONS_ACCOUNT).unwrap();
    let value = f.host.runtime.block_on(reopened.read(key.clone())).unwrap().unwrap();
    assert_eq!(RealtimeOptions::parse(value.expose_secret()).unwrap().auth_mode, RealtimeAuthMode::Headers);
    f.call("remove_credential", json!({"account": OMNI_REALTIME_OPTIONS_ACCOUNT,"provider":provider})).unwrap();
    let after = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    assert!(f.host.runtime.block_on(after.read(key)).unwrap().is_none());
}
