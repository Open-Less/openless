use super::*;
use base64::Engine;
use disk::{Crypto, CryptoError, Stage, AAD};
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
    fail_seal_error: Mutex<Option<CryptoError>>,
    fail_open_error: Mutex<Option<CryptoError>>,
    fail_marker_error: Mutex<Option<CryptoError>>,
    fail_migration_complete: Mutex<Option<CryptoError>>,
    migrated: AtomicBool,
    legacy_v2_key_present: AtomicBool,
    pause_seal: Mutex<Option<Arc<Pause>>>,
    marks: AtomicU64,
}
impl FakeCrypto {
    const V3_XOR: u8 = 0xa7;
    const V3_TAG: [u8; 16] = [0x39; 16];
    const LEGACY_V2_XOR: u8 = 0x5c;
    const LEGACY_V2_TAG: [u8; 16] = [0x7e; 16];

    fn seal_with_legacy_v2_key(&self, plaintext: &[u8]) -> Vec<u8> {
        self.legacy_v2_key_present.store(true, Ordering::SeqCst);
        self.migrated.store(true, Ordering::SeqCst);
        let nonce = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let mut packet = vec![12];
        packet.extend(nonce.to_le_bytes());
        packet.extend([0x22; 4]);
        packet.extend(plaintext.iter().map(|b| b ^ Self::LEGACY_V2_XOR));
        packet.extend(Self::LEGACY_V2_TAG);
        packet
    }

    fn v2_envelope_for_packet(packet: &[u8]) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "format": "openless-android-credentials",
            "version": 2,
            "account": "credentials.v1",
            "nonce": base64::engine::general_purpose::STANDARD.encode(&packet[1..13]),
            "ciphertext": base64::engine::general_purpose::STANDARD.encode(&packet[13..]),
        }))
        .unwrap()
    }
}
impl Crypto for FakeCrypto {
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        assert!(
            aad == AAD
                || aad == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT.as_bytes()
                || SyncSecretAccount::new(std::str::from_utf8(aad).unwrap()).is_ok()
        );
        if let Some(error) = self.fail_seal_error.lock().unwrap().take() {
            return Err(error);
        }
        if self.fail_seal.swap(false, Ordering::SeqCst) {
            return Err(CryptoError::TemporarilyUnavailable);
        }
        if let Some(pause) = self.pause_seal.lock().unwrap().take() {
            pause.entered.send(()).unwrap();
            pause.resume.lock().unwrap().recv().unwrap();
        }
        let nonce = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let mut packet = vec![12];
        packet.extend(nonce.to_le_bytes());
        packet.extend([0x51; 4]);
        packet.extend(plaintext.iter().map(|b| b ^ Self::V3_XOR));
        packet.extend(Self::V3_TAG);
        if self.fail_verification.swap(false, Ordering::SeqCst) {
            *packet.last_mut().unwrap() = 0;
        }
        Ok(Zeroizing::new(packet))
    }
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        assert!(
            aad == AAD
                || aad == openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT.as_bytes()
                || SyncSecretAccount::new(std::str::from_utf8(aad).unwrap()).is_ok()
        );
        if let Some(error) = self.fail_open_error.lock().unwrap().take() {
            return Err(error);
        }
        if self.fail_open.swap(false, Ordering::SeqCst) {
            return Err(CryptoError::TemporarilyUnavailable);
        }
        if packet.first() != Some(&12) || packet.len() < 29 {
            return Err(CryptoError::Malformed);
        }
        let tag = &packet[packet.len() - 16..];
        let body = &packet[13..packet.len() - 16];
        if tag == Self::V3_TAG {
            return Ok(Zeroizing::new(
                body.iter().map(|b| b ^ Self::V3_XOR).collect(),
            ));
        }
        if self.legacy_v2_key_present.load(Ordering::SeqCst) && tag == Self::LEGACY_V2_TAG {
            return Ok(Zeroizing::new(
                body.iter().map(|b| b ^ Self::LEGACY_V2_XOR).collect(),
            ));
        }
        Err(CryptoError::AuthenticationFailed)
    }
    fn migration_complete(&self) -> Result<bool, CryptoError> {
        if let Some(error) = self.fail_migration_complete.lock().unwrap().take() {
            return Err(error);
        }
        Ok(self.migrated.load(Ordering::SeqCst))
    }
    fn mark_migration_complete(&self) -> Result<(), CryptoError> {
        if let Some(error) = self.fail_marker_error.lock().unwrap().take() {
            return Err(error);
        }
        if self.fail_marker.swap(false, Ordering::SeqCst) {
            return Err(CryptoError::TemporarilyUnavailable);
        }
        self.migrated.store(true, Ordering::SeqCst);
        self.marks.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
struct Fixture {
    host: Arc<crate::Host>,
    store: AndroidCredentials,
    crypto: Arc<FakeCrypto>,
    root: std::path::PathBuf,
    cleanup_root: std::path::PathBuf,
    roots: CredentialRoots,
    keep_root: bool,
}
impl Fixture {
    fn unique_root(label: &str) -> std::path::PathBuf {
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
        root
    }
    fn new(label: &str) -> Self {
        let root = Self::unique_root(label);
        Self::open_at(root, Arc::new(FakeCrypto::default()))
    }
    fn open_at(root: std::path::PathBuf, crypto: Arc<FakeCrypto>) -> Self {
        let roots = CredentialRoots::primary_only(root.clone());
        Self::open_roots(root, roots, crypto)
    }
    fn open_roots(
        cleanup_root: std::path::PathBuf,
        roots: CredentialRoots,
        crypto: Arc<FakeCrypto>,
    ) -> Self {
        let primary = roots.primary.clone();
        let store = AndroidCredentials::with_roots_and_crypto(roots.clone(), crypto.clone());
        let host = crate::build_with_credentials(primary.clone(), Arc::new(store.clone())).unwrap();
        Self {
            host,
            store,
            crypto,
            root: primary,
            cleanup_root,
            roots,
            keep_root: false,
        }
    }
    /// Real restart through the standard host constructor, preserving `encrypted-sync/` state.
    fn restart(mut self) -> Self {
        let cleanup_root = self.cleanup_root.clone();
        let roots = self.roots.clone();
        let crypto = self.crypto.clone();
        self.keep_root = true;
        drop(self);
        Self::open_roots(cleanup_root, roots, crypto)
    }
    fn gate(&self) -> Arc<SyncWriteGate> {
        self.store.storage.gate.lock().unwrap().clone().unwrap()
    }
    fn status(&self, prefs: UserPreferences) -> CredentialsStatus {
        self.host
            .runtime
            .block_on(self.store.status(prefs))
            .unwrap()
    }

    fn assert_omni_modes(&self) {
        use openless_core::shared_types::PipelineMode;
        let ordinary = self.status(UserPreferences::default());
        assert_eq!(ordinary.pipeline_mode, PipelineMode::Traditional);
        assert!(!ordinary.omni_configured);
        let multimodal = self.status(UserPreferences {
            pipeline_mode: PipelineMode::Multimodal,
            multimodal_pipeline_enabled: true,
            ..UserPreferences::default()
        });
        assert_eq!(multimodal.pipeline_mode, PipelineMode::Multimodal);
        assert!(multimodal.omni_configured);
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
    fn read_secret(&self, ns: CredentialNamespace, id: &str, account: &str) -> Option<String> {
        let key = CredentialKey::new(ns, Some(id.into()), account).unwrap();
        self.host
            .runtime
            .block_on(self.store.read(key))
            .unwrap()
            .map(|s| s.expose_secret().to_owned())
    }
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.store.storage.disk.path).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.host.runtime.block_on(self.host.backend.shutdown());
        if !self.keep_root && !std::thread::panicking() {
            assert!(self.cleanup_root.is_absolute());
            assert_eq!(
                self.cleanup_root.parent(),
                Some(std::env::temp_dir().as_path())
            );
            assert!(!self.cleanup_root.is_symlink());
            assert!(self
                .cleanup_root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("android-v2-credential-test-"));
            let _ = std::fs::remove_dir_all(&self.cleanup_root);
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
    let row = rows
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

    // Enabled channel selection wins over stale preferences and exposes provider_type.
    let second_asr = f.create("asr", "volcengine");
    assert_ne!(second_asr, id);
    f.call(
        "reorder_channels",
        json!({"kind":"asr", "ids":[second_asr, local, id]}),
    )
    .unwrap();
    f.put(&second_asr, "volcengine.app_key", "fixture-app-2")
        .unwrap();
    f.put(&second_asr, "volcengine.access_key", "fixture-access-2")
        .unwrap();
    let stale_prefs = UserPreferences {
        active_asr_provider: "openai-compatible".into(),
        active_llm_provider: "ark".into(),
        ..UserPreferences::default()
    };
    let selected = f.status(stale_prefs.clone());
    assert_eq!(selected.active_asr_provider, "volcengine");
    assert!(selected.asr_configured);
    assert!(selected.volcengine_configured);

    // Custom local-endpoint LLM needs no API key via shared api_key_required rules,
    // and disabling it blocks fallback to stale preferences.
    let custom_llm = f.create("llm", "custom");
    f.put(&custom_llm, "ark.endpoint", "http://127.0.0.1:8080/v1")
        .unwrap();
    f.put(&custom_llm, "ark.model_id", "local-model").unwrap();
    let llm_ready = f.status(stale_prefs);
    assert_eq!(llm_ready.active_llm_provider, "custom");
    assert!(llm_ready.llm_configured);
    assert!(llm_ready.ark_configured);

    f.call(
        "set_channel_enabled",
        json!({"kind":"asr","id":second_asr,"enabled":false}),
    )
    .unwrap();
    f.call(
        "set_channel_enabled",
        json!({"kind":"asr","id":local,"enabled":false}),
    )
    .unwrap();
    f.call(
        "set_channel_enabled",
        json!({"kind":"llm","id":custom_llm,"enabled":false}),
    )
    .unwrap();
    let disabled_prefs = UserPreferences {
        active_asr_provider: "volcengine".into(),
        active_llm_provider: "ark".into(),
        ..UserPreferences::default()
    };
    let disabled = f.status(disabled_prefs);
    assert!(!disabled.asr_configured);
    assert!(!disabled.volcengine_configured);
    assert!(!disabled.llm_configured);
    assert!(!disabled.ark_configured);

    assert!(disabled.active_asr_provider.is_empty());
    assert!(disabled.active_llm_provider.is_empty());
}

#[test]
fn realtime_auth_readiness_follows_pipeline_mode() {
    let f = Fixture::new("realtime-ready");
    // Realtime headers auth is gated in Traditional mode and ready in Multimodal mode.
    f.put(
        "openai-realtime",
        "omni.endpoint",
        "wss://gateway.example/realtime",
    )
    .unwrap();
    f.put("openai-realtime", "omni.model", "fixture-model")
        .unwrap();
    f.put(
        "openai-realtime",
        OMNI_REALTIME_OPTIONS_ACCOUNT,
        r#"{"authMode":"headers"}"#,
    )
    .unwrap();
    f.store
        .storage
        .mutate(|root| {
            root["omni"]["active"] = json!("openai-realtime");
            Ok(((), true))
        })
        .unwrap();
    f.assert_omni_modes();
}

#[test]
fn only_active_siwc_requires_host_support() {
    let f = Fixture::new("siwc-disabled");
    // Disabled-only SIWC channel is reported unconfigured; active SIWC remains unsupported.
    f.store
        .storage
        .mutate(|root| {
            root["providers"]["llm"]["siwc-only"] = json!({
                "providerType": openless_core::siwc::PROVIDER_ID,
                "order": 0,
                "enabled": false,
                "displayName": "Disabled SIWC"
            });
            Ok(((), true))
        })
        .unwrap();
    let disabled_siwc = f.status(UserPreferences::default());
    assert!(disabled_siwc.active_llm_provider.is_empty());
    assert!(!disabled_siwc.llm_configured);
    f.store
        .storage
        .mutate(|root| {
            root["providers"]["llm"]["siwc-only"]["enabled"] = json!(true);
            Ok(((), true))
        })
        .unwrap();
    assert_eq!(
        f.host
            .runtime
            .block_on(f.store.status(UserPreferences::default()))
            .unwrap_err()
            .code,
        BackendErrorCode::Unsupported
    );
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
        let blocked = f.put(&id, "ark.api_key", "must-not-write").unwrap_err();
        assert!(blocked.contains("uncertain"));
        assert_eq!(
            f.read_root()["providers"]["llm"][&id]["apiKey"],
            "uncertain-new"
        );
        // A separate handle bound to the same gate (without restart reconciliation)
        // must also be fenced by persisted `incomplete_mutations`.
        let peer = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
        peer.bind_sync_gate(f.gate()).unwrap();
        let peer_key =
            CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap();
        assert_eq!(
            f.host
                .runtime
                .block_on(peer.write(peer_key, SecretValue::new("peer-must-not-write")))
                .unwrap_err()
                .code,
            BackendErrorCode::OutcomeUnknown
        );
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
        b"e30=", // base64("{}") - missing required version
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
    // Once migrated, replacing the main file with legacy base64 is rejected as a downgrade.
    let legacy = base64::engine::general_purpose::STANDARD.encode(br#"{"version":1}"#);
    std::fs::write(&f.store.storage.disk.path, &legacy).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert_eq!(f.bytes(), legacy.as_bytes());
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
        .unwrap()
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
            .persist(root.to_string().as_bytes(), &[], &mut changed)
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
    f.put(
        provider,
        OMNI_REALTIME_OPTIONS_ACCOUNT,
        r#"{"authMode":"headers"}"#,
    )
    .unwrap();
    assert!(f
        .put(
            provider,
            OMNI_REALTIME_OPTIONS_ACCOUNT,
            r#"{"authMode":"invalid"}"#
        )
        .is_err());
    let reopened = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    let key = CredentialKey::new(
        CredentialNamespace::Omni,
        Some(provider.into()),
        OMNI_REALTIME_OPTIONS_ACCOUNT,
    )
    .unwrap();
    let value = f
        .host
        .runtime
        .block_on(reopened.read(key.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(
        RealtimeOptions::parse(value.expose_secret())
            .unwrap()
            .auth_mode,
        openless_core::omni::realtime_options::RealtimeAuthMode::Headers
    );
    f.call(
        "remove_credential",
        json!({"account": OMNI_REALTIME_OPTIONS_ACCOUNT,"provider":provider}),
    )
    .unwrap();
    let after = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    assert!(f.host.runtime.block_on(after.read(key)).unwrap().is_none());
}

fn legacy_fixture_payload() -> Value {
    json!({
        "version": 1,
        "active": {"asr": "volcengine", "llm": "ark"},
        "providers": {
            "asr": {
                "volcengine": {
                    "providerType": "volcengine",
                    "displayName": "Legacy ASR",
                    "order": 0,
                    "enabled": true,
                    "appKey": "fixture-legacy-app-key",
                    "accessKey": "fixture-legacy-access-key",
                    "lastTest": {"ok": true, "latencyMs": 88, "at": 1700000000, "error": null}
                }
            },
            "llm": {
                "ark": {
                    "providerType": "ark",
                    "displayName": "Legacy LLM",
                    "order": 0,
                    "enabled": true,
                    "apiKey": "fixture-legacy-llm-secret",
                    "model": "ep-legacy-model",
                    "baseURL": "https://example.invalid/v3"
                }
            }
        },
        "omni": {
            "active": "custom",
            "providers": {
                "custom": {
                    "apiKey": "fixture-legacy-omni-secret",
                    "baseURL": "https://omni.example.invalid/v1",
                    "model": "omni-model"
                }
            }
        },
        "marketplace": {
            "githubAccessToken": "gho_legacy_bearer_must_be_scrubbed"
        },
        "futureNativeField": {"keep": "yes"}
    })
}

fn encode_legacy_base64(value: &Value) -> String {
    base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(value).unwrap())
}

#[test]
fn legacy_base64_migrates_losslessly_to_v2_and_survives_restart() {
    let root = Fixture::unique_root("legacy-cold-upgrade");
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("credentials.enc.json");
    let legacy = encode_legacy_base64(&legacy_fixture_payload());
    std::fs::write(&path, &legacy).unwrap();

    let crypto = Arc::new(FakeCrypto::default());
    let mut f = Fixture::open_at(root, crypto);

    // Cold-start backend.start() warms status and migrates legacy base64 into a verified v2 envelope.
    // Under default Traditional pipeline mode, Core gates `omniConfigured` to false while preserving
    // the migrated Omni channel configuration losslessly for Multimodal mode.
    let status = f.call("get_credentials", json!({})).unwrap();
    assert_eq!(status["pipelineMode"], "traditional");
    assert_eq!(status["asrConfigured"], true);
    assert_eq!(status["llmConfigured"], true);
    assert_eq!(status["omniConfigured"], false);
    assert!(f.crypto.migrated.load(Ordering::SeqCst));
    assert!(!f.store.storage.disk.pending().exists());
    assert!(!f.store.storage.disk.temporary().exists());

    let disk_bytes = f.bytes();
    let disk_text = String::from_utf8_lossy(&disk_bytes);
    assert!(disk_text.starts_with('{'));
    let envelope: Value = serde_json::from_slice(&disk_bytes).unwrap();
    assert_eq!(envelope["format"], "openless-android-credentials");
    assert_eq!(envelope["version"], 2);
    assert_eq!(envelope["account"], "credentials.v1");
    for secret in [
        "fixture-legacy-app-key",
        "fixture-legacy-access-key",
        "fixture-legacy-llm-secret",
        "fixture-legacy-omni-secret",
        "gho_legacy_bearer_must_be_scrubbed",
    ] {
        assert!(!disk_text.contains(secret));
        assert!(!status.to_string().contains(secret));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let decrypted = f.read_root();
    assert!(decrypted.get("marketplace").is_none());
    assert_eq!(decrypted["futureNativeField"]["keep"], "yes");
    assert_eq!(decrypted["omni"], legacy_fixture_payload()["omni"]);
    assert_eq!(
        decrypted["providers"]["asr"]["volcengine"]["appKey"],
        "fixture-legacy-app-key"
    );
    assert_eq!(
        decrypted["providers"]["asr"]["volcengine"]["accessKey"],
        "fixture-legacy-access-key"
    );
    assert_eq!(
        decrypted["providers"]["llm"]["ark"]["baseURL"],
        "https://example.invalid/v3"
    );
    assert_eq!(
        decrypted["providers"]["llm"]["ark"]["model"],
        "ep-legacy-model"
    );

    let check_migration = |fixture: &Fixture| {
        fixture.assert_omni_modes();
        assert_eq!(
            fixture
                .host
                .runtime
                .block_on(fixture.store.active_provider(ProviderSlot::Omni))
                .unwrap(),
            "custom"
        );
        for (account, value) in [
            ("omni.api_key", "fixture-legacy-omni-secret"),
            ("omni.endpoint", "https://omni.example.invalid/v1"),
            ("omni.model", "omni-model"),
        ] {
            assert_eq!(
                fixture
                    .read_secret(CredentialNamespace::Omni, "custom", account)
                    .as_deref(),
                Some(value)
            );
        }
    };
    check_migration(&f);
    f = f.restart();
    check_migration(&f);
    assert_eq!(f.call("get_credentials", json!({})).unwrap(), status);

    let llm_secret = f
        .host
        .runtime
        .block_on(
            f.store.read(
                CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                    .unwrap(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(llm_secret.expose_secret(), "fixture-legacy-llm-secret");

    let asr_channels = f.call("list_channels", json!({"kind": "asr"})).unwrap();
    assert_eq!(asr_channels[0]["name"], "Legacy ASR");
    assert_eq!(asr_channels[0]["lastTest"]["latencyMs"], 88);

    // Subsequent writes succeed and persist across another restart.
    f.put("ark", "ark.api_key", "rotated-post-upgrade-secret")
        .unwrap();
    f = f.restart();
    let rotated = f
        .host
        .runtime
        .block_on(
            f.store.read(
                CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                    .unwrap(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(rotated.expose_secret(), "rotated-post-upgrade-secret");
}

#[test]
fn legacy_tmp_recovery_handles_missing_and_truncated_target_with_restart() {
    for truncate_target in [false, true] {
        let root = Fixture::unique_root(if truncate_target {
            "legacy-tmp-truncated"
        } else {
            "legacy-tmp-missing"
        });
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("credentials.enc.json");
        let legacy_tmp = path.with_extension("legacy.tmp");
        if truncate_target {
            std::fs::write(&path, b"").unwrap();
        }
        let payload = json!({
            "version": 1,
            "active": {"asr": "volcengine", "llm": "ark"},
            "providers": {
                "llm": {
                    "ark": {
                        "providerType": "ark",
                        "displayName": "Recovered Legacy",
                        "apiKey": "fixture-recovered-tmp-secret",
                        "model": "ep-recovered"
                    }
                }
            }
        });
        std::fs::write(&legacy_tmp, encode_legacy_base64(&payload)).unwrap();

        let crypto = Arc::new(FakeCrypto::default());
        let mut f = Fixture::open_at(root, crypto);

        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert!(f.crypto.migrated.load(Ordering::SeqCst));
        assert!(
            !legacy_tmp.exists(),
            ".legacy.tmp must be scrubbed after v2 commit"
        );
        assert!(path.exists());
        let disk_bytes = f.bytes();
        let disk_text = String::from_utf8_lossy(&disk_bytes);
        assert!(disk_text.starts_with('{'));
        assert!(!disk_text.contains("fixture-recovered-tmp-secret"));

        f = f.restart();
        assert!(!legacy_tmp.exists());
        let secret = f
            .host
            .runtime
            .block_on(
                f.store.read(
                    CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                        .unwrap(),
                ),
            )
            .unwrap()
            .unwrap();
        assert_eq!(secret.expose_secret(), "fixture-recovered-tmp-secret");
    }
}

#[test]
fn post_migration_rejects_legacy_base64_and_legacy_tmp_downgrade() {
    let f = Fixture::new("downgrade-isolation");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "authenticated-v2-secret")
        .unwrap();
    assert!(f.crypto.migrated.load(Ordering::SeqCst));

    let injected = encode_legacy_base64(&json!({
        "version": 1,
        "providers": {"llm": {"attacker": {"providerType": "openai", "apiKey": "sk-attacker"}}}
    }));

    // Direct overwrite with legacy base64 must be rejected without mutating disk.
    std::fs::write(&f.store.storage.disk.path, &injected).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert!(f.call("list_channels", json!({"kind": "llm"})).is_err());
    assert!(f
        .call(
            "create_channel",
            json!({"kind": "llm", "providerType": "openai"})
        )
        .is_err());
    assert_eq!(f.bytes(), injected.as_bytes());

    // Missing or truncated main file paired with .legacy.tmp must also be rejected after migration.
    for empty_main in [false, true] {
        if empty_main {
            std::fs::write(&f.store.storage.disk.path, b"").unwrap();
        } else {
            let _ = std::fs::remove_file(&f.store.storage.disk.path);
        }
        let legacy_tmp = f.store.storage.disk.legacy();
        std::fs::write(&legacy_tmp, &injected).unwrap();
        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f
            .call(
                "create_channel",
                json!({"kind": "llm", "providerType": "openai"})
            )
            .is_err());
        assert_eq!(std::fs::read(&legacy_tmp).unwrap(), injected.as_bytes());
        assert_eq!(f.store.storage.disk.path.exists(), empty_main);
    }
}

#[test]
fn corrupt_legacy_and_legacy_tmp_inputs_fail_closed_without_overwrite() {
    let bad_main_cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"   \n\t ".to_vec(),
        b"not-valid-base64!!!".to_vec(),
        base64::engine::general_purpose::STANDARD
            .encode(b"")
            .into_bytes(),
        base64::engine::general_purpose::STANDARD
            .encode(b"not-json")
            .into_bytes(),
        base64::engine::general_purpose::STANDARD
            .encode(b"{}")
            .into_bytes(),
        base64::engine::general_purpose::STANDARD
            .encode(br#"{"version":1,"providers":"corrupt"}"#)
            .into_bytes(),
        base64::engine::general_purpose::STANDARD
            .encode(br#"{"version":1,"marketplace":{"unknown":true}}"#)
            .into_bytes(),
        br#"{"format":"openless-android-credentials","version":2,"account":"credentials.v1","nonce":"AAAA","ciphertext":"AAAA","extra":1}"#.to_vec(),
        br#"{"format":"openless-android-credentials""#.to_vec(),
    ];

    for bytes in bad_main_cases {
        let f = Fixture::new("corrupt-main");
        std::fs::write(&f.store.storage.disk.path, &bytes).unwrap();
        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f
            .call(
                "create_channel",
                json!({"kind": "llm", "providerType": "openai"})
            )
            .is_err());
        assert_eq!(f.bytes(), bytes);
        assert_eq!(f.crypto.marks.load(Ordering::SeqCst), 0);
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

    let bad_legacy_tmp_cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"not-base64!".to_vec(),
        base64::engine::general_purpose::STANDARD
            .encode(b"not-json")
            .into_bytes(),
        base64::engine::general_purpose::STANDARD
            .encode(b"{}")
            .into_bytes(),
        br#"{"format":"openless-android-credentials","version":2}"#.to_vec(),
    ];

    for bytes in bad_legacy_tmp_cases {
        for truncate_main in [false, true] {
            let f = Fixture::new("corrupt-legacy-tmp");
            if truncate_main {
                std::fs::write(&f.store.storage.disk.path, b"").unwrap();
            }
            let legacy_tmp = f.store.storage.disk.legacy();
            std::fs::write(&legacy_tmp, &bytes).unwrap();
            assert!(f.call("get_credentials", json!({})).is_err());
            assert!(f
                .call(
                    "create_channel",
                    json!({"kind": "llm", "providerType": "openai"})
                )
                .is_err());
            assert_eq!(std::fs::read(&legacy_tmp).unwrap(), bytes);
            assert_eq!(f.crypto.marks.load(Ordering::SeqCst), 0);
        }
    }
}

fn ark_legacy_payload(secret: &str, model: &str) -> Value {
    json!({
        "version": 1,
        "active": {"asr": "volcengine", "llm": "ark"},
        "providers": {
            "llm": {
                "ark": {
                    "providerType": "ark",
                    "displayName": "Legacy Ark",
                    "apiKey": secret,
                    "model": model
                }
            }
        }
    })
}

#[cfg(unix)]
fn set_private_dir_mode(dir: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(not(unix))]
fn set_private_dir_mode(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
}

#[test]
fn legacy_migration_faults_preserve_legacy_before_commit_and_recover_across_real_restart() {
    let mut payload = ark_legacy_payload("fixture-fault-secret", "ep-fault");
    payload["marketplace"] = json!({"githubAccessToken": "gho_legacy_fault_bearer"});
    let encoded = encode_legacy_base64(&payload);

    #[derive(Clone, Copy)]
    enum SourceKind {
        Main,
        LegacyTmp,
        JsonTmp,
        TrustedCacheDir,
    }

    // Pre-commit faults leave every source (including sole-copy `.json.tmp` and legacy dir)
    // completely intact without poisoning SyncWriteGate, and stay cleanly retryable.
    for source in [
        SourceKind::Main,
        SourceKind::LegacyTmp,
        SourceKind::JsonTmp,
        SourceKind::TrustedCacheDir,
    ] {
        for stage in [Stage::BeforeTemp, Stage::AfterTempSync] {
            let sandbox = Fixture::unique_root("legacy-precommit");
            let files_dir = sandbox.join("files");
            let cache_dir = sandbox.join("cache");
            set_private_dir_mode(&sandbox);
            set_private_dir_mode(&files_dir);
            set_private_dir_mode(&cache_dir);
            let roots = CredentialRoots::from_app_private_dirs(
                &sandbox,
                &files_dir,
                Some(&cache_dir),
                None,
                None,
            );
            let f = Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default()));
            let source_path = match source {
                SourceKind::Main => f.store.storage.disk.path.clone(),
                SourceKind::LegacyTmp => {
                    std::fs::write(&f.store.storage.disk.path, b"").unwrap();
                    f.store.storage.disk.legacy()
                }
                SourceKind::JsonTmp => f.store.storage.disk.temporary(),
                SourceKind::TrustedCacheDir => {
                    let dir = cache_dir.join("OpenLess");
                    set_private_dir_mode(&dir);
                    dir.join("credentials.enc.json")
                }
            };
            std::fs::write(&source_path, &encoded).unwrap();
            *f.store.storage.disk.fault.lock().unwrap() = Some(stage);

            assert!(f.call("get_credentials", json!({})).is_err());
            assert_eq!(std::fs::read(&source_path).unwrap(), encoded.as_bytes());
            assert!(!f.store.storage.disk.pending().exists());
            assert!(!f.crypto.migrated.load(Ordering::SeqCst));
            assert!(!f.gate().recovery_required().unwrap());

            // Immediate retry succeeds and migrates to encrypted v2, scrubbing legacy sources & bearer.
            let status = f.call("get_credentials", json!({})).unwrap();
            assert_eq!(status["llmConfigured"], true);
            assert!(f.crypto.migrated.load(Ordering::SeqCst));
            assert!(!f.store.storage.disk.legacy().exists());
            assert!(!f.store.storage.disk.temporary().exists());
            if matches!(source, SourceKind::TrustedCacheDir) {
                assert!(!source_path.exists());
            }
            let disk_text = String::from_utf8_lossy(&f.bytes()).into_owned();
            assert!(disk_text.starts_with('{'));
            assert!(!disk_text.contains("gho_legacy_fault_bearer"));
            assert!(f.read_root().get("marketplace").is_none());
        }
    }

    // Post-commit-barrier faults in pure local migration retain a verified v2 candidate without
    // poisoning SyncWriteGate (`encrypted-sync/generation.json` stays untouched across restart).
    for source in [
        SourceKind::Main,
        SourceKind::LegacyTmp,
        SourceKind::JsonTmp,
        SourceKind::TrustedCacheDir,
    ] {
        for stage in [
            Stage::AfterPendingSync,
            Stage::AfterMarker,
            Stage::AfterRename,
        ] {
            let sandbox = Fixture::unique_root("legacy-postcommit");
            let files_dir = sandbox.join("files");
            let cache_dir = sandbox.join("cache");
            set_private_dir_mode(&sandbox);
            set_private_dir_mode(&files_dir);
            set_private_dir_mode(&cache_dir);
            let roots = CredentialRoots::from_app_private_dirs(
                &sandbox,
                &files_dir,
                Some(&cache_dir),
                None,
                None,
            );
            let mut f = Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default()));
            let legacy_cache_file = cache_dir.join("OpenLess").join("credentials.enc.json");
            match source {
                SourceKind::Main => std::fs::write(&f.store.storage.disk.path, &encoded).unwrap(),
                SourceKind::LegacyTmp => {
                    std::fs::write(&f.store.storage.disk.path, b"").unwrap();
                    std::fs::write(f.store.storage.disk.legacy(), &encoded).unwrap();
                }
                SourceKind::JsonTmp => {
                    std::fs::write(f.store.storage.disk.temporary(), &encoded).unwrap();
                }
                SourceKind::TrustedCacheDir => {
                    set_private_dir_mode(legacy_cache_file.parent().unwrap());
                    std::fs::write(&legacy_cache_file, &encoded).unwrap();
                }
            }
            *f.store.storage.disk.fault.lock().unwrap() = Some(stage);

            assert!(f.call("get_credentials", json!({})).is_err());
            assert!(
                !f.gate().recovery_required().unwrap(),
                "pure local migration fault at {stage:?} must not leave a SyncWriteGate orphan"
            );
            assert_eq!(
                f.read_root()["providers"]["llm"]["ark"]["apiKey"],
                "fixture-fault-secret"
            );
            if stage != Stage::AfterRename {
                assert!(f.store.storage.disk.pending().exists());
            }

            // Real restart through the standard constructor, preserving `encrypted-sync/` as-is:
            // backend.start() finishes promotion/cleanup and normal mutations work immediately.
            f = f.restart();
            assert!(!f.gate().recovery_required().unwrap());
            assert_eq!(
                f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
                true
            );
            assert!(!f.store.storage.disk.pending().exists());
            assert!(!f.store.storage.disk.legacy().exists());
            assert!(!f.store.storage.disk.temporary().exists());
            assert!(!legacy_cache_file.exists());
            assert!(String::from_utf8_lossy(&f.bytes()).starts_with('{'));

            f.call(
                "rename_channel",
                json!({"kind": "llm", "id": "ark", "name": "Recovered Name"}),
            )
            .unwrap();
            f = f.restart();
            assert_eq!(
                f.read_root()["providers"]["llm"]["ark"]["apiKey"],
                "fixture-fault-secret"
            );
            assert_eq!(
                f.read_root()["providers"]["llm"]["ark"]["displayName"],
                "Recovered Name"
            );
            assert!(f.read_root().get("marketplace").is_none());
        }
    }
}

#[test]
fn corrupt_pending_and_stale_tmp_interruptions_with_legacy_source() {
    let payload = json!({
        "version": 1,
        "providers": {"llm": {"ark": {"providerType": "ark", "apiKey": "fixture-legacy-intact", "model": "m"}}}
    });
    let encoded = encode_legacy_base64(&payload);

    // Corrupt .json.pending alongside valid legacy file fails closed without overwriting legacy file.
    let f = Fixture::new("legacy-corrupt-pending");
    std::fs::write(&f.store.storage.disk.path, &encoded).unwrap();
    std::fs::write(f.store.storage.disk.pending(), b"corrupt-pending").unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert!(f
        .call(
            "rename_channel",
            json!({"kind": "llm", "id": "ark", "name": "x"})
        )
        .is_err());
    assert_eq!(f.bytes(), encoded.as_bytes());
    assert_eq!(
        std::fs::read(f.store.storage.disk.pending()).unwrap(),
        b"corrupt-pending"
    );

    // Unrecognized non-vault bytes do not authorize deleting an unrelated file.
    let f2 = Fixture::new("legacy-stale-tmp");
    std::fs::write(&f2.store.storage.disk.path, &encoded).unwrap();
    std::fs::write(f2.store.storage.disk.temporary(), b"partial-aborted-tmp").unwrap();
    assert_eq!(
        f2.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    assert_eq!(
        std::fs::read(f2.store.storage.disk.temporary()).unwrap(),
        b"partial-aborted-tmp"
    );
    assert!(String::from_utf8_lossy(&f2.bytes()).starts_with('{'));
}

#[test]
fn keystore_failures_preserve_legacy_and_v2_without_fake_success() {
    let payload = json!({
        "version": 1,
        "active": {"asr": "volcengine", "llm": "ark"},
        "providers": {"llm": {"ark": {"providerType": "ark", "apiKey": "sk-never-leak-keystore-err", "model": "m"}}}
    });
    let encoded = encode_legacy_base64(&payload);

    // Keystore errors during migration_complete or seal preserve legacy bytes without fake success.
    for err_kind in [
        CryptoError::KeyMissingOrInvalidated,
        CryptoError::AuthenticationFailed,
        CryptoError::TemporarilyUnavailable,
        CryptoError::Malformed,
    ] {
        let f = Fixture::new("ks-legacy-gate");
        std::fs::write(&f.store.storage.disk.path, &encoded).unwrap();
        *f.crypto.fail_migration_complete.lock().unwrap() = Some(err_kind);
        let msg = f.call("get_credentials", json!({})).unwrap_err();
        assert!(!msg.contains("sk-never-leak-keystore-err"));
        assert_eq!(f.bytes(), encoded.as_bytes());
        assert!(!f.store.storage.disk.legacy().exists());
        assert!(!f.crypto.migrated.load(Ordering::SeqCst));

        *f.crypto.fail_seal_error.lock().unwrap() = Some(err_kind);
        let msg = f.call("get_credentials", json!({})).unwrap_err();
        assert!(!msg.contains("sk-never-leak-keystore-err"));
        assert_eq!(f.bytes(), encoded.as_bytes());
        assert!(!f.store.storage.disk.legacy().exists());
        assert!(!f.crypto.migrated.load(Ordering::SeqCst));

        // Once Keystore recovers, retry succeeds losslessly.
        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert!(f.crypto.migrated.load(Ordering::SeqCst));
    }

    // Keystore open failures on an existing v2 vault never delete/reset the user's ciphertext.
    let f = Fixture::new("ks-v2-preserve");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "sk-never-wipe-v2").unwrap();
    let v2_bytes = f.bytes();
    for err_kind in [
        CryptoError::KeyMissingOrInvalidated,
        CryptoError::AuthenticationFailed,
        CryptoError::TemporarilyUnavailable,
        CryptoError::Malformed,
    ] {
        *f.crypto.fail_open_error.lock().unwrap() = Some(err_kind);
        let msg = f.call("get_credentials", json!({})).unwrap_err();
        assert!(!msg.contains("sk-never-wipe-v2"));
        assert_eq!(f.bytes(), v2_bytes);
    }
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
}

#[test]
fn beta1_v2_key_identity_opens_and_rotates_to_v3_key_on_write() {
    let root = Fixture::unique_root("beta1-v2-key");
    std::fs::create_dir_all(&root).unwrap();
    let crypto = Arc::new(FakeCrypto::default());
    let beta1_root = json!({
        "version": 1,
        "active": {"asr": "volcengine", "llm": "ark"},
        "providers": {
            "llm": {
                "ark": {
                    "providerType": "ark",
                    "displayName": "Beta1 Channel",
                    "apiKey": "fixture-beta1-secret",
                    "model": "ep-beta1"
                }
            }
        }
    });
    let packet = crypto.seal_with_legacy_v2_key(&serde_json::to_vec(&beta1_root).unwrap());
    let envelope = FakeCrypto::v2_envelope_for_packet(&packet);
    std::fs::write(root.join("credentials.enc.json"), &envelope).unwrap();

    let mut f = Fixture::open_at(root, crypto);
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    let read_before = f
        .host
        .runtime
        .block_on(
            f.store.read(
                CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                    .unwrap(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(read_before.expose_secret(), "fixture-beta1-secret");

    // Writing a new field re-seals under the current v3 key identity; even if legacy v2 key is
    // later gone, the rotated v3 envelope opens cleanly across restart.
    f.put("ark", "ark.model_id", "ep-beta2").unwrap();
    f.crypto
        .legacy_v2_key_present
        .store(false, Ordering::SeqCst);
    f = f.restart();
    let read_after = f
        .host
        .runtime
        .block_on(
            f.store.read(
                CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                    .unwrap(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(read_after.expose_secret(), "fixture-beta1-secret");
}

#[test]
fn unbound_and_recovery_fenced_reads_preserve_legacy_readonly() {
    let payload = json!({
        "version": 1,
        "active": {"asr": "volcengine", "llm": "ark"},
        "providers": {"llm": {"ark": {"providerType": "ark", "apiKey": "fixture-readonly-legacy", "model": "m"}}}
    });
    let encoded = encode_legacy_base64(&payload);

    // Unbound standalone handle reads legacy base64 and .legacy.tmp without mutating disk.
    let f = Fixture::new("unbound-legacy-ro");
    let legacy_tmp = f.store.storage.disk.legacy();
    std::fs::write(&legacy_tmp, &encoded).unwrap();
    let unbound = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
    let value = f
        .host
        .runtime
        .block_on(
            unbound.read(
                CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                    .unwrap(),
            ),
        )
        .unwrap()
        .unwrap();
    assert_eq!(value.expose_secret(), "fixture-readonly-legacy");
    assert!(!f.store.storage.disk.path.exists());
    assert_eq!(std::fs::read(&legacy_tmp).unwrap(), encoded.as_bytes());
    assert!(!f.crypto.migrated.load(Ordering::SeqCst));

    // When SyncWriteGate requires recovery, reads remain strictly read-only without mutating disk.
    let gate = f.store.storage.gate.lock().unwrap().clone().unwrap();
    drop(gate.begin_mutation().unwrap());
    assert!(gate.recovery_required().unwrap());
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    assert!(!f.store.storage.disk.path.exists());
    assert_eq!(std::fs::read(&legacy_tmp).unwrap(), encoded.as_bytes());
    assert!(!f.crypto.migrated.load(Ordering::SeqCst));
}

#[test]
fn orphaned_legacy_tmp_does_not_override_valid_v2_and_is_cleaned_on_mutation() {
    let f = Fixture::new("orphaned-legacy-tmp");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "v2-authoritative-secret")
        .unwrap();
    let legacy_tmp = f.store.storage.disk.legacy();
    std::fs::write(
        &legacy_tmp,
        encode_legacy_base64(&json!({
            "version": 1,
            "providers": {"llm": {"stale": {"providerType": "openai", "apiKey": "stale-secret"}}}
        })),
    )
    .unwrap();

    // Valid v2 main file takes precedence over orphaned .legacy.tmp.
    let secret = f
        .host
        .runtime
        .block_on(f.store.read(
            CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap(),
        ))
        .unwrap()
        .unwrap();
    assert_eq!(secret.expose_secret(), "v2-authoritative-secret");

    // Next mutation scrubs the orphaned .legacy.tmp.
    f.call(
        "rename_channel",
        json!({"kind": "llm", "id": id, "name": "Cleaned"}),
    )
    .unwrap();
    assert!(!legacy_tmp.exists());
}

#[cfg(unix)]
#[test]
fn symlink_credential_paths_fail_closed() {
    use std::os::unix::fs::symlink;

    for target_name in [
        "credentials.enc.json",
        "credentials.enc.legacy.tmp",
        "credentials.enc.json.pending",
        "credentials.enc.json.tmp",
    ] {
        let f = Fixture::new("symlink-reject");
        let outside = f.root.join("decoy-target");
        std::fs::write(&outside, b"decoy-must-not-be-read-or-truncated").unwrap();
        let link = f.root.join(target_name);
        symlink(&outside, &link).unwrap();

        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f
            .call(
                "create_channel",
                json!({"kind": "llm", "providerType": "openai"})
            )
            .is_err());
        assert_eq!(
            std::fs::read(&outside).unwrap(),
            b"decoy-must-not-be-read-or-truncated"
        );
    }
}

#[cfg(unix)]
#[test]
fn hardlink_credential_paths_never_truncate_sqlite_or_other_files() {
    let sqlite_payload = b"SQLite format 3\0synthetic-protected-database-image";
    for target_name in [
        "credentials.enc.legacy.tmp",
        "credentials.enc.json.tmp",
        "credentials.enc.json.pending",
        "credentials.enc.json",
    ] {
        // Test both when vault is empty AND when a valid v2 vault already exists.
        for pre_populate_v2 in [false, true] {
            if pre_populate_v2 && target_name == "credentials.enc.json" {
                continue;
            }
            let f = Fixture::new("hardlink-reject");
            let id = if pre_populate_v2 {
                let id = f.create("llm", "openai");
                f.put(&id, "ark.api_key", "v2-secret").unwrap();
                Some(id)
            } else {
                None
            };
            let sqlite = f.root.join("openless.sqlite3");
            std::fs::write(&sqlite, sqlite_payload).unwrap();
            let link = f.root.join(target_name);
            std::fs::hard_link(&sqlite, &link).unwrap();

            assert!(f.call("get_credentials", json!({})).is_err());
            if let Some(id) = id {
                assert!(f
                    .call(
                        "rename_channel",
                        json!({"kind": "llm", "id": id, "name": "MustFail"}),
                    )
                    .is_err());
            } else {
                assert!(f
                    .call(
                        "create_channel",
                        json!({"kind": "llm", "providerType": "openai"}),
                    )
                    .is_err());
            }
            assert_eq!(
                std::fs::read(&sqlite).unwrap(),
                sqlite_payload,
                "hardlinked {target_name} must never truncate SQLite"
            );
        }
    }

    // Hardlink inside a trusted legacy directory must also fail closed without truncating SQLite.
    let sandbox = Fixture::unique_root("hardlink-legacy-dir");
    let files_dir = sandbox.join("files");
    let cache_dir = sandbox.join("cache");
    let cache_openless = cache_dir.join("OpenLess");
    for d in [&sandbox, &files_dir, &cache_dir, &cache_openless] {
        set_private_dir_mode(d);
    }
    let roots =
        CredentialRoots::from_app_private_dirs(&sandbox, &files_dir, Some(&cache_dir), None, None);
    let f = Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default()));
    let sqlite = f.root.join("openless.sqlite3");
    std::fs::write(&sqlite, sqlite_payload).unwrap();
    std::fs::hard_link(&sqlite, cache_openless.join("credentials.enc.json")).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert!(f
        .call(
            "create_channel",
            json!({"kind": "llm", "providerType": "openai"}),
        )
        .is_err());
    assert_eq!(std::fs::read(&sqlite).unwrap(), sqlite_payload);
}

#[cfg(unix)]
#[test]
fn verified_removal_enforces_nlink_one_identity_and_recognized_content() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Fixture::unique_root("verified-remove");
    set_private_dir_mode(&dir);
    let legacy = encode_legacy_base64(&ark_legacy_payload("sk-verified-remove", "ep-rm"));

    // 1. Hardlink to a valid legacy file (`nlink == 2`) is rejected without truncating either link.
    let a = dir.join("a.legacy.tmp");
    let b = dir.join("b.backup");
    std::fs::write(&a, &legacy).unwrap();
    let id_before_link = disk::inspect_owned_regular(&a).unwrap().unwrap();
    std::fs::hard_link(&a, &b).unwrap();
    assert!(disk::remove_verified_file(&a, id_before_link, legacy.as_bytes()).is_err());
    assert_eq!(std::fs::read(&b).unwrap(), legacy.as_bytes());
    assert_eq!(std::fs::read(&a).unwrap(), legacy.as_bytes());
    std::fs::remove_file(&b).unwrap();

    // 2. Unrecognized content (e.g. SQLite bytes even with `nlink == 1`) is rejected intact.
    let foreign = dir.join("foreign.legacy.tmp");
    let sqlite_bytes = b"SQLite format 3\0never-erase";
    std::fs::write(&foreign, sqlite_bytes).unwrap();
    let foreign_id = disk::inspect_owned_regular(&foreign).unwrap().unwrap();
    assert!(disk::remove_verified_file(&foreign, foreign_id, legacy.as_bytes()).is_err());
    assert!(disk::remove_verified_file(&foreign, foreign_id, &[]).is_err());
    assert_eq!(std::fs::read(&foreign).unwrap(), sqlite_bytes);

    // 3. Identity swap after inspection is rejected without deleting the replacement file.
    let swapped = dir.join("swapped.legacy.tmp");
    std::fs::write(&swapped, &legacy).unwrap();
    let stale_id = disk::inspect_owned_regular(&swapped).unwrap().unwrap();
    std::fs::remove_file(&swapped).unwrap();
    std::fs::write(&swapped, b"different-replacement").unwrap();
    assert!(disk::remove_verified_file(&swapped, stale_id, legacy.as_bytes()).is_err());
    assert_eq!(std::fs::read(&swapped).unwrap(), b"different-replacement");

    // 4. Recognized single-link owned file with matching identity (even 0o400 read-only) is unlinked without truncation.
    let readonly = dir.join("readonly.legacy.tmp");
    std::fs::write(&readonly, &legacy).unwrap();
    std::fs::set_permissions(&readonly, std::fs::Permissions::from_mode(0o400)).unwrap();
    let ro_id = disk::inspect_owned_regular(&readonly).unwrap().unwrap();
    disk::remove_verified_file(&readonly, ro_id, legacy.as_bytes()).unwrap();
    assert!(!readonly.exists());

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn trusted_app_private_roots_migrate_legacy_and_v2_and_never_scan_public_tmp() {
    let sandbox = Fixture::unique_root("trusted-roots");
    let files_dir = sandbox.join("files");
    let cache_dir = sandbox.join("cache");
    let tauri_dir = sandbox.join("tauri-legacy");
    let public_tmp = Fixture::unique_root("public-tmp-decoy");
    set_private_dir_mode(&sandbox);
    set_private_dir_mode(&files_dir);
    set_private_dir_mode(&cache_dir);
    set_private_dir_mode(&tauri_dir);
    set_private_dir_mode(&public_tmp);
    #[cfg(unix)]
    let escape_link = {
        let link = sandbox.join("escape-link");
        std::os::unix::fs::symlink(&public_tmp, &link).unwrap();
        link
    };

    // Place a decoy credential file in public_tmp; it must never be scanned, read, or removed.
    let public_openless = public_tmp.join("OpenLess");
    set_private_dir_mode(&public_openless);
    let public_cred = public_openless.join("credentials.enc.json");
    let decoy_bytes = encode_legacy_base64(&ark_legacy_payload("sk-public-decoy", "ep-decoy"));
    std::fs::write(&public_cred, &decoy_bytes).unwrap();

    // Out-of-sandbox paths, public tmp, `..`, and escaping symlinks are rejected by CredentialRoots.
    let rejected_roots = CredentialRoots::from_app_private_dirs(
        &sandbox,
        &files_dir,
        Some(&cache_dir),
        Some(&public_tmp),
        Some(&std::env::temp_dir()),
    );
    assert!(!rejected_roots
        .legacy_dirs
        .iter()
        .any(|d| d.starts_with(&public_tmp)));
    assert!(!rejected_roots
        .legacy_dirs
        .iter()
        .any(|d| d == &std::env::temp_dir().join("OpenLess")));
    #[cfg(unix)]
    {
        let symlink_roots = CredentialRoots::from_app_private_dirs(
            &sandbox,
            &files_dir,
            None,
            Some(&escape_link),
            Some(&sandbox.join("../outside")),
        );
        assert!(!symlink_roots
            .legacy_dirs
            .iter()
            .any(|d| d.to_string_lossy().contains("public-tmp-decoy")));
        assert!(!symlink_roots
            .legacy_dirs
            .iter()
            .any(|d| d.to_string_lossy().contains("outside")));
    }

    // 1. Recover legacy base64 (with old bearer token) from trusted TAURI_ANDROID_APP_DATA_DIR.
    let roots = CredentialRoots::from_app_private_dirs(
        &sandbox,
        &files_dir,
        Some(&cache_dir),
        Some(&tauri_dir),
        Some(&public_tmp),
    );
    let tauri_cred = tauri_dir.join("OpenLess").join("credentials.enc.json");
    set_private_dir_mode(tauri_cred.parent().unwrap());
    let mut legacy = ark_legacy_payload("sk-tauri-legacy", "ep-tauri");
    legacy["marketplace"] = json!({"githubAccessToken": "gho_tauri_old_bearer"});
    std::fs::write(&tauri_cred, encode_legacy_base64(&legacy)).unwrap();

    let crypto = Arc::new(FakeCrypto::default());
    let mut f = Fixture::open_roots(sandbox.clone(), roots.clone(), crypto.clone());
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
            .as_deref(),
        Some("sk-tauri-legacy")
    );
    assert!(
        !tauri_cred.exists(),
        "migrated legacy-dir file must be removed after v2 commit"
    );
    assert!(f.store.storage.disk.path.exists());
    assert!(f.crypto.migrated.load(Ordering::SeqCst));
    assert!(f.read_root().get("marketplace").is_none());
    assert_eq!(std::fs::read(&public_cred).unwrap(), decoy_bytes.as_bytes());

    // 2. Post-migration: removing primary and planting legacy base64 in cacheDir must NOT bypass v2 marker.
    std::fs::remove_file(&f.store.storage.disk.path).unwrap();
    let cache_cred = cache_dir.join("OpenLess").join("credentials.enc.json");
    set_private_dir_mode(cache_cred.parent().unwrap());
    let downgrade_bytes = encode_legacy_base64(&ark_legacy_payload("sk-downgrade", "ep-down"));
    std::fs::write(&cache_cred, &downgrade_bytes).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert_eq!(
        std::fs::read(&cache_cred).unwrap(),
        downgrade_bytes.as_bytes()
    );
    assert!(!f.store.storage.disk.path.exists());

    // 3. Valid v2 envelope in trusted cacheDir migrates cleanly into primary even when `migrated == true`.
    let v2_packet = crypto.seal_with_legacy_v2_key(
        &serde_json::to_vec(&ark_legacy_payload("sk-cache-v2", "ep-cache-v2")).unwrap(),
    );
    std::fs::write(&cache_cred, FakeCrypto::v2_envelope_for_packet(&v2_packet)).unwrap();
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    assert!(!cache_cred.exists());
    f = f.restart();
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
            .as_deref(),
        Some("sk-cache-v2")
    );
    assert_eq!(std::fs::read(&public_cred).unwrap(), decoy_bytes.as_bytes());

    drop(f);
    std::fs::remove_dir_all(&public_tmp).unwrap();
}

#[test]
fn json_tmp_sole_copy_recovers_legacy_and_v2_and_enforces_marker_and_fail_closed() {
    let legacy = encode_legacy_base64(&ark_legacy_payload("sk-json-tmp-sole", "ep-tmp"));

    // 1. Legacy base64 in `.json.tmp` with missing or 0-byte main recovers losslessly (both primary & cacheDir).
    for empty_main in [false, true] {
        let root = Fixture::unique_root("json-tmp-legacy");
        set_private_dir_mode(&root);
        let main = root.join("credentials.enc.json");
        let tmp = main.with_extension("json.tmp");
        if empty_main {
            std::fs::write(&main, b"").unwrap();
        }
        std::fs::write(&tmp, &legacy).unwrap();

        let mut f = Fixture::open_at(root, Arc::new(FakeCrypto::default()));
        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert!(!tmp.exists());
        assert!(f.crypto.migrated.load(Ordering::SeqCst));
        f = f.restart();
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
                .as_deref(),
            Some("sk-json-tmp-sole")
        );
    }

    // 2. Post-migration: legacy base64 in `.json.tmp` with missing main is rejected (no marker bypass).
    let f = Fixture::new("json-tmp-downgrade");
    f.crypto.migrated.store(true, Ordering::SeqCst);
    let tmp = f.store.storage.disk.temporary();
    std::fs::write(&tmp, &legacy).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert_eq!(std::fs::read(&tmp).unwrap(), legacy.as_bytes());
    assert!(!f.store.storage.disk.path.exists());

    // 3. Valid v2 envelope in `.json.tmp` with missing main recovers even when `migrated == true`.
    let root = Fixture::unique_root("json-tmp-v2");
    set_private_dir_mode(&root);
    let crypto = Arc::new(FakeCrypto::default());
    let packet = crypto.seal_with_legacy_v2_key(
        &serde_json::to_vec(&ark_legacy_payload("sk-json-tmp-v2", "ep-tmp-v2")).unwrap(),
    );
    let tmp = root.join("credentials.enc.json.tmp");
    std::fs::write(&tmp, FakeCrypto::v2_envelope_for_packet(&packet)).unwrap();
    let mut f = Fixture::open_at(root, crypto);
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    assert!(!tmp.exists());
    f = f.restart();
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
            .as_deref(),
        Some("sk-json-tmp-v2")
    );

    // 4. Corrupt `.json.tmp` when main is missing/empty fails closed and preserves `.json.tmp`.
    let f = Fixture::new("json-tmp-corrupt");
    let tmp = f.store.storage.disk.temporary();
    std::fs::write(&tmp, b"truncated-sole-copy").unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert!(f
        .call(
            "create_channel",
            json!({"kind": "llm", "providerType": "openai"})
        )
        .is_err());
    assert_eq!(std::fs::read(&tmp).unwrap(), b"truncated-sole-copy");
}

#[test]
fn conflicting_vaults_preserve_all_files_and_return_explicit_conflict_error() {
    let payload_a = encode_legacy_base64(&ark_legacy_payload("sk-conflict-a", "ep-a"));
    let payload_b = encode_legacy_base64(&ark_legacy_payload("sk-conflict-b", "ep-b"));

    // 1. Two trusted legacy directories with different credentials conflict without deleting either.
    {
        let sandbox = Fixture::unique_root("conflict-two-legacy-dirs");
        let files_dir = sandbox.join("files");
        let cache_dir = sandbox.join("cache");
        let tauri_dir = sandbox.join("tauri-legacy");
        for d in [&sandbox, &files_dir, &cache_dir, &tauri_dir] {
            set_private_dir_mode(d);
        }
        let tauri_cred = tauri_dir.join("OpenLess").join("credentials.enc.json");
        let cache_cred = cache_dir.join("OpenLess").join("credentials.enc.json");
        set_private_dir_mode(tauri_cred.parent().unwrap());
        set_private_dir_mode(cache_cred.parent().unwrap());
        std::fs::write(&tauri_cred, &payload_a).unwrap();
        std::fs::write(&cache_cred, &payload_b).unwrap();

        let roots = CredentialRoots::from_app_private_dirs(
            &sandbox,
            &files_dir,
            Some(&cache_dir),
            Some(&tauri_dir),
            None,
        );
        let f = Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default()));
        let err = f.call("get_credentials", json!({})).unwrap_err();
        assert!(err.contains("conflicting"), "unexpected error: {err}");
        assert!(f
            .call(
                "create_channel",
                json!({"kind": "llm", "providerType": "openai"})
            )
            .is_err());
        assert_eq!(std::fs::read(&tauri_cred).unwrap(), payload_a.as_bytes());
        assert_eq!(std::fs::read(&cache_cred).unwrap(), payload_b.as_bytes());
        assert!(!f.store.storage.disk.path.exists());
    }

    // 2. Primary v2 vault + diverging trusted legacy directory conflict without deleting either.
    {
        let sandbox = Fixture::unique_root("conflict-primary-vs-legacy");
        let files_dir = sandbox.join("files");
        let cache_dir = sandbox.join("cache");
        for d in [&sandbox, &files_dir, &cache_dir] {
            set_private_dir_mode(d);
        }
        let roots = CredentialRoots::from_app_private_dirs(
            &sandbox,
            &files_dir,
            Some(&cache_dir),
            None,
            None,
        );
        let f = Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default()));
        let id = f.create("llm", "openai");
        f.put(&id, "ark.api_key", "sk-primary-v2").unwrap();
        let primary_before = f.bytes();

        let cache_cred = cache_dir.join("OpenLess").join("credentials.enc.json");
        set_private_dir_mode(cache_cred.parent().unwrap());
        std::fs::write(&cache_cred, &payload_b).unwrap();

        let err = f.call("get_credentials", json!({})).unwrap_err();
        assert!(err.contains("conflicting"), "unexpected error: {err}");
        assert!(f.put(&id, "ark.api_key", "sk-overwrite").is_err());
        assert_eq!(f.bytes(), primary_before);
        assert_eq!(std::fs::read(&cache_cred).unwrap(), payload_b.as_bytes());
    }

    // 3. Same-dir conflict: valid legacy main vs different valid legacy `.json.tmp`.
    {
        let f = Fixture::new("conflict-main-vs-json-tmp");
        std::fs::write(&f.store.storage.disk.path, &payload_a).unwrap();
        std::fs::write(f.store.storage.disk.temporary(), &payload_b).unwrap();
        let err = f.call("get_credentials", json!({})).unwrap_err();
        assert!(err.contains("conflicting"), "unexpected error: {err}");
        assert_eq!(f.bytes(), payload_a.as_bytes());
        assert_eq!(
            std::fs::read(f.store.storage.disk.temporary()).unwrap(),
            payload_b.as_bytes()
        );
    }

    // 4. Same-dir conflict: missing main with diverging `.legacy.tmp` and `.json.tmp`.
    {
        let f = Fixture::new("conflict-legacy-tmp-vs-json-tmp");
        std::fs::write(f.store.storage.disk.legacy(), &payload_a).unwrap();
        std::fs::write(f.store.storage.disk.temporary(), &payload_b).unwrap();
        let err = f.call("get_credentials", json!({})).unwrap_err();
        assert!(err.contains("conflicting"), "unexpected error: {err}");
        assert_eq!(
            std::fs::read(f.store.storage.disk.legacy()).unwrap(),
            payload_a.as_bytes()
        );
        assert_eq!(
            std::fs::read(f.store.storage.disk.temporary()).unwrap(),
            payload_b.as_bytes()
        );
    }
}

#[test]
fn uncertain_user_mutation_recovers_across_real_restart_and_rejects_corrupt_pending() {
    for stage in [
        Stage::AfterPendingSync,
        Stage::AfterMarker,
        Stage::AfterRename,
    ] {
        let mut f = Fixture::new("user-uncertain-restart");
        let id = f.create("llm", "openai");
        f.put(&id, "ark.api_key", "old-user-secret").unwrap();
        *f.store.storage.disk.fault.lock().unwrap() = Some(stage);

        let err = f
            .put(&id, "ark.api_key", "uncertain-user-secret")
            .unwrap_err();
        assert!(err.contains("uncertain"));
        assert!(f.gate().recovery_required().unwrap());
        assert!(f.put(&id, "ark.api_key", "blocked-before-restart").is_err());
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
                .as_deref(),
            Some("uncertain-user-secret")
        );

        // Real restart without manually deleting `encrypted-sync/`:
        // NativeGraph's RestoreRuntimeEffects + AndroidCredentials::export_sync_credentials
        // reconcile and clear the gate automatically during `backend.start()`.
        f = f.restart();
        assert!(!f.gate().recovery_required().unwrap());
        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert!(!f.store.storage.disk.pending().exists());
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
                .as_deref(),
            Some("uncertain-user-secret")
        );

        f.put(&id, "ark.api_key", "post-restart-secret").unwrap();
        f = f.restart();
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
                .as_deref(),
            Some("post-restart-secret")
        );
    }

    // Negative check: corrupted `.json.pending` on restart MUST keep SyncWriteGate fenced.
    let mut f = Fixture::new("user-uncertain-corrupt-restart");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "good-secret").unwrap();
    *f.store.storage.disk.fault.lock().unwrap() = Some(Stage::AfterPendingSync);
    assert!(f.put(&id, "ark.api_key", "pending-secret").is_err());
    assert!(f.gate().recovery_required().unwrap());
    std::fs::write(f.store.storage.disk.pending(), b"corrupt-pending-bytes").unwrap();

    f = f.restart();
    assert!(
        f.gate().recovery_required().unwrap(),
        "corrupt vault must fail reconciliation and keep SyncWriteGate fenced"
    );
    assert!(f.put(&id, "ark.api_key", "must-stay-blocked").is_err());
    assert_eq!(
        std::fs::read(f.store.storage.disk.pending()).unwrap(),
        b"corrupt-pending-bytes"
    );
}

#[test]
fn sync_metadata_fault_allows_clean_local_credential_edit_but_fences_uncertain_commit() {
    let root = Fixture::unique_root("sync-metadata-fault");
    let sync_dir = root.join("encrypted-sync");
    std::fs::create_dir_all(&sync_dir).unwrap();
    std::fs::write(sync_dir.join("generation.json"), b"{corrupt-sync-metadata").unwrap();

    let f = Fixture::open_at(root, Arc::new(FakeCrypto::default()));
    assert!(f.gate().recovery_required().unwrap());
    assert!(matches!(
        f.gate().recovery_state().unwrap(),
        openless_core::local_store::GateRecoveryState::SyncMetadataDirty {
            metadata_fault: true,
            incomplete_mutations: 0,
            ..
        }
    ));

    // Pure sync metadata fault without orphaned mutations does not block clean local edits.
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "local-edit-works").unwrap();
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
            .as_deref(),
        Some("local-edit-works")
    );

    // Even in degraded mode (incomplete_mutations == 0), an uncertain credential commit latches
    // in-process protection so subsequent writes cannot overwrite the unconfirmed candidate.
    *f.store.storage.disk.fault.lock().unwrap() = Some(Stage::AfterRename);
    let err = f.put(&id, "ark.api_key", "degraded-uncertain").unwrap_err();
    assert!(err.contains("uncertain"));
    let blocked = f.put(&id, "ark.api_key", "must-not-overwrite").unwrap_err();
    assert!(blocked.contains("uncertain"));
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
            .as_deref(),
        Some("degraded-uncertain")
    );
}

#[test]
fn local_migration_does_not_overlap_business_mutations_in_process_or_multiprocess() {
    let encoded = encode_legacy_base64(&ark_legacy_payload("sk-concurrent-legacy", "ep-init"));

    // 1. In-process: while another Core business mutation holds SyncWriteGate, legacy migration
    // defers (read stays strictly read-only without mutating disk) and completes once idle.
    {
        let f = Fixture::new("defer-while-gate-busy");
        std::fs::write(&f.store.storage.disk.path, &encoded).unwrap();
        let active_business_permit = f.gate().begin_mutation().unwrap();
        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert_eq!(
            f.bytes(),
            encoded.as_bytes(),
            "migration must not mutate disk concurrently with an active business mutation"
        );
        assert!(!f.crypto.migrated.load(Ordering::SeqCst));
        active_business_permit.commit(ChangeOrigin::User).unwrap();

        assert_eq!(
            f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
            true
        );
        assert!(f.crypto.migrated.load(Ordering::SeqCst));
        assert!(String::from_utf8_lossy(&f.bytes()).starts_with('{'));
    }

    // 2. Multi-process IME + Main App simulation: two independent AndroidCredentials instances
    // (separate mutations/operation mutexes and separate SyncWriteGates, sharing ONLY `data_dir`
    // and kernel `flock`) race migration against business writes with zero clobbering.
    {
        let f = Fixture::new("multiprocess-flock");
        std::fs::write(&f.store.storage.disk.path, &encoded).unwrap();

        let ime_gate_root = Fixture::unique_root("ime-peer-gate");
        std::fs::create_dir_all(&ime_gate_root).unwrap();
        let ime_gate = openless_core::local_store::gate::open_for_data_dir(&ime_gate_root).unwrap();
        let ime_store = AndroidCredentials::with_crypto(&f.root, f.crypto.clone());
        ime_store.bind_sync_gate(ime_gate).unwrap();

        // Pause Main App migration inside `seal()`, verify OS `flock` blocks non-blocking probes
        // AND peer IME business write waits instead of overlapping.
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        *f.crypto.pause_seal.lock().unwrap() = Some(Arc::new(Pause {
            entered: entered_tx,
            resume: Mutex::new(resume_rx),
        }));

        let main_host = f.host.clone();
        let ime_runtime = f.host.runtime.clone();
        let ime_peer = ime_store.clone();
        let lock_file_path = f.store.storage.disk.lock_path();

        std::thread::scope(|scope| {
            let main_migration = scope
                .spawn(move || crate::dispatch(&main_host, "get_credentials", json!({})).unwrap());
            entered_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();

            #[cfg(unix)]
            {
                use std::os::unix::io::AsRawFd;
                let probe = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&lock_file_path)
                    .unwrap();
                let rc = unsafe { libc::flock(probe.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
                assert_eq!(rc, -1, "kernel flock must be held during migration");
                assert_eq!(
                    std::io::Error::last_os_error().kind(),
                    std::io::ErrorKind::WouldBlock
                );
            }

            let ime_done = Arc::new(AtomicBool::new(false));
            let ime_done_flag = ime_done.clone();
            let ime_write = scope.spawn(move || {
                let key = CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("ark".into()),
                    "ark.endpoint",
                )
                .unwrap();
                ime_runtime
                    .block_on(
                        ime_peer.write(key, SecretValue::new("https://ime.example.invalid/v1")),
                    )
                    .unwrap();
                ime_done_flag.store(true, Ordering::SeqCst);
            });

            std::thread::sleep(std::time::Duration::from_millis(40));
            assert!(
                !ime_done.load(Ordering::SeqCst),
                "peer process write must wait on flock until migration finishes"
            );

            resume_tx.send(()).unwrap();
            assert_eq!(main_migration.join().unwrap()["llmConfigured"], true);
            ime_write.join().unwrap();
        });

        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
                .as_deref(),
            Some("sk-concurrent-legacy")
        );
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, "ark", "ark.endpoint")
                .as_deref(),
            Some("https://ime.example.invalid/v1")
        );

        // Concurrent multi-field RMW across Main App + IME handles loses zero updates.
        let barrier = Arc::new(std::sync::Barrier::new(4));
        std::thread::scope(|scope| {
            let main_host = f.host.clone();
            let b1 = barrier.clone();
            let t1 = scope.spawn(move || {
                b1.wait();
                crate::dispatch(
                    &main_host,
                    "set_credential",
                    json!({"provider":"ark","account":"ark.model_id","value":"ep-main-race"}),
                )
                .unwrap();
            });
            let ime_rt = f.host.runtime.clone();
            let ime_s = ime_store.clone();
            let b2 = barrier.clone();
            let t2 = scope.spawn(move || {
                b2.wait();
                let key = CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some("ark".into()),
                    "ark.temperature",
                )
                .unwrap();
                ime_rt
                    .block_on(ime_s.write(key, SecretValue::new("0.4")))
                    .unwrap();
            });
            let main_host2 = f.host.clone();
            let b3 = barrier.clone();
            let t3 = scope.spawn(move || {
                b3.wait();
                assert_eq!(
                    crate::dispatch(&main_host2, "get_credentials", json!({})).unwrap()
                        ["llmConfigured"],
                    true
                );
            });
            let ime_rt2 = f.host.runtime.clone();
            let ime_s2 = ime_store.clone();
            let b4 = barrier.clone();
            let t4 = scope.spawn(move || {
                b4.wait();
                let key =
                    CredentialKey::new(CredentialNamespace::Llm, Some("ark".into()), "ark.api_key")
                        .unwrap();
                assert_eq!(
                    ime_rt2
                        .block_on(ime_s2.read(key))
                        .unwrap()
                        .unwrap()
                        .expose_secret(),
                    "sk-concurrent-legacy"
                );
            });
            t1.join().unwrap();
            t2.join().unwrap();
            t3.join().unwrap();
            t4.join().unwrap();
        });

        let root = f.read_root();
        assert_eq!(
            root["providers"]["llm"]["ark"]["apiKey"],
            "sk-concurrent-legacy"
        );
        assert_eq!(
            root["providers"]["llm"]["ark"]["baseURL"],
            "https://ime.example.invalid/v1"
        );
        assert_eq!(root["providers"]["llm"]["ark"]["model"], "ep-main-race");
        assert_eq!(root["providers"]["llm"]["ark"]["temperature"], 0.4);
        let _ = std::fs::remove_dir_all(&ime_gate_root);
    }
}

#[test]
fn legacy_bearer_and_pre_migration_backup_stay_intact_on_error_and_clean_on_success() {
    let f = Fixture::new("bearer-and-backup");
    let mut payload = ark_legacy_payload("sk-provider-keep", "ep-keep");
    payload["marketplace"] = json!({"githubAccessToken": "gho_never_leak_or_keep"});
    let encoded = encode_legacy_base64(&payload);
    std::fs::write(&f.store.storage.disk.path, &encoded).unwrap();

    // Pre-migration backup file and SQLite database alongside credentials.
    let backup = f.root.join("credentials.enc.json.bak");
    let sqlite = f.root.join("openless.sqlite3");
    std::fs::write(&backup, b"pre-migration-backup-bytes").unwrap();
    std::fs::write(&sqlite, b"SQLite format 3\0keep-intact").unwrap();

    // Keystore failure preserves legacy file and backups and never leaks token/secret.
    *f.crypto.fail_seal_error.lock().unwrap() = Some(CryptoError::TemporarilyUnavailable);
    let err = f.call("get_credentials", json!({})).unwrap_err();
    assert!(!err.contains("gho_never_leak_or_keep"));
    assert!(!err.contains("sk-provider-keep"));
    assert_eq!(f.bytes(), encoded.as_bytes());
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        b"pre-migration-backup-bytes"
    );
    assert_eq!(
        std::fs::read(&sqlite).unwrap(),
        b"SQLite format 3\0keep-intact"
    );

    // Retry succeeds, strips old bearer token completely, and never touches unrelated backups.
    assert_eq!(
        f.call("get_credentials", json!({})).unwrap()["llmConfigured"],
        true
    );
    let disk_text = String::from_utf8_lossy(&f.bytes()).into_owned();
    assert!(disk_text.starts_with('{'));
    assert!(!disk_text.contains("gho_never_leak_or_keep"));
    assert!(f.read_root().get("marketplace").is_none());
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        b"pre-migration-backup-bytes"
    );
    assert_eq!(
        std::fs::read(&sqlite).unwrap(),
        b"SQLite format 3\0keep-intact"
    );
}

#[test]
fn empty_omni_id_recovers_only_identical_custom_configurations() {
    for (active, duplicate) in [("", false), ("qwen3-omni", true)] {
        let f = Fixture::new("legacy-empty-omni");
        let mut payload = legacy_fixture_payload();
        let mut entry = payload["omni"]["providers"]["custom"].take();
        entry["extension"] = json!({"unknown": true});
        payload["omni"] = json!({"active": active, "providers": {"": entry}});
        entry["providerType"] = json!("custom");
        if duplicate {
            payload["omni"]["providers"]["custom"] = entry.clone();
        }
        std::fs::write(&f.store.storage.disk.path, encode_legacy_base64(&payload)).unwrap();
        f.call("get_credentials", json!({})).unwrap();
        let f = f.restart();
        let root = f.read_root();
        assert_eq!(root["omni"]["providers"], json!({"custom": entry}));
        assert_eq!(
            root["omni"]["active"],
            if active.is_empty() { "custom" } else { active }
        );
    }
    let f = Fixture::new("legacy-omni-conflict");
    let mut payload = legacy_fixture_payload();
    payload["omni"]["providers"][""] = payload["omni"]["providers"]["custom"].clone();
    payload["omni"]["providers"][""]["extraHeaders"] = json!({"X-Fixture": "alternate"});
    let bytes = encode_legacy_base64(&payload);
    std::fs::write(&f.store.storage.disk.path, &bytes).unwrap();
    assert!(f.call("get_credentials", json!({})).is_err());
    assert_eq!(f.bytes(), bytes.as_bytes());
}

#[test]
fn temporary_keystore_failure_never_discards_an_encrypted_sibling() {
    let f = Fixture::new("recoverable-temporary-key-failure");
    let legacy = encode_legacy_base64(&ark_legacy_payload("older", "model"));
    let packet = f.crypto.seal_with_legacy_v2_key(
        &serde_json::to_vec(&ark_legacy_payload("newer", "model")).unwrap(),
    );
    let encrypted = FakeCrypto::v2_envelope_for_packet(&packet);
    f.crypto.migrated.store(false, Ordering::SeqCst);
    let tmp = f.store.storage.disk.temporary();
    std::fs::write(&f.store.storage.disk.path, &legacy).unwrap();
    std::fs::write(&tmp, &encrypted).unwrap();
    *f.crypto.fail_open_error.lock().unwrap() = Some(CryptoError::TemporarilyUnavailable);
    // First open is unavailable. On retry both are readable but they conflict.
    for _ in 0..2 {
        assert!(f.call("get_credentials", json!({})).is_err());
        assert!(f.crypto.fail_open_error.lock().unwrap().is_none());
        assert_eq!(std::fs::read(&tmp).unwrap(), encrypted);
        assert_eq!(f.bytes(), legacy.as_bytes());
        assert!(!f.gate().recovery_required().unwrap());
    }
}

fn fixture_with_old_dir(label: &str) -> (Fixture, std::path::PathBuf) {
    let sandbox = Fixture::unique_root(label);
    let old_dir = sandbox.join("cache/OpenLess");
    set_private_dir_mode(&old_dir);
    let old = old_dir.join("credentials.enc.json");
    let roots = CredentialRoots {
        primary: sandbox.join("files/OpenLess"),
        legacy_dirs: vec![old_dir],
    };
    (
        Fixture::open_roots(sandbox, roots, Arc::new(FakeCrypto::default())),
        old,
    )
}

#[test]
fn cleanup_interruption_cannot_hide_an_authenticated_main() {
    let (f, old) = fixture_with_old_dir("cleanup-restart");
    let id = f.create("llm", "openai");
    f.put(&id, "ark.api_key", "fixture-main").unwrap();
    std::fs::write(&old, b"").unwrap();
    std::fs::write(f.store.storage.disk.legacy(), b"").unwrap();
    let f = f.restart();
    assert_eq!(
        f.read_secret(CredentialNamespace::Llm, &id, "ark.api_key")
            .as_deref(),
        Some("fixture-main")
    );
    assert!(!old.exists());
    assert!(!f.store.storage.disk.legacy().exists());
}

#[test]
fn migration_precedes_user_changes_when_first_write_is_interrupted() {
    for stage in [
        Stage::AfterPendingSync,
        Stage::AfterMarker,
        Stage::AfterRename,
    ] {
        let (f, old) = fixture_with_old_dir("migration-and-change");
        std::fs::write(
            &old,
            encode_legacy_base64(&ark_legacy_payload("before", "model")),
        )
        .unwrap();
        *f.store.storage.disk.fault.lock().unwrap() = Some(stage);
        let mut edited = false;
        let result = f.store.storage.mutate(|root| {
            edited = true;
            root["providers"]["llm"]["ark"]["apiKey"] = json!("after");
            Ok(((), true))
        });
        assert!(result.is_err());
        assert!(!edited);
        assert!(!f.gate().recovery_required().unwrap());
        let f = f.restart();
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
                .as_deref(),
            Some("before")
        );
        assert!(!old.exists());
        f.put("ark", "ark.api_key", "after").unwrap();
        assert_eq!(
            f.restart()
                .read_secret(CredentialNamespace::Llm, "ark", "ark.api_key")
                .as_deref(),
            Some("after")
        );
    }
}

#[test]
fn lock_failure_and_in_place_replacement_never_lose_user_data() {
    let f = Fixture::new("lock-fault");
    let lock = f.store.storage.disk.lock_path();
    if lock.exists() {
        std::fs::remove_file(&lock).unwrap();
    }
    std::fs::create_dir(&lock).unwrap();
    assert!(f.store.storage.mutate(|_| Ok(((), true))).is_err());
    assert!(!f.gate().recovery_required().unwrap());
    std::fs::remove_dir(&lock).unwrap();
    let backup = f.store.storage.disk.legacy();
    let before = encode_legacy_base64(&ark_legacy_payload("before", "model"));
    let after = encode_legacy_base64(&ark_legacy_payload("latest", "model"));
    assert_eq!(before.len(), after.len());
    std::fs::write(&backup, &before).unwrap();
    let id = disk::inspect_owned_regular(&backup).unwrap().unwrap();
    std::fs::write(&backup, &after).unwrap();
    assert!(disk::remove_verified_file(&backup, id, before.as_bytes()).is_err());
    assert_eq!(std::fs::read(&backup).unwrap(), after.as_bytes());
}

#[test]
fn interrupted_old_temp_does_not_mask_the_only_usable_vault() {
    for encrypted in [false, true] {
        for incomplete in [b"".as_slice(), br#"{"format":"openless-android-cre"#] {
            let f = Fixture::new("old-temp-and-omni");
            let payload = json!({
                "version": 2, "omni": {"active": "", "providers": {
                    "": {"apiKey": "kept", "baseURL": "https://example.invalid", "model": "legacy"}
                }}
            });
            let image = if encrypted {
                let sealed = f
                    .crypto
                    .seal_with_legacy_v2_key(&serde_json::to_vec(&payload).unwrap());
                FakeCrypto::v2_envelope_for_packet(&sealed)
            } else {
                encode_legacy_base64(&payload).into_bytes()
            };
            let tmp = f.store.storage.disk.temporary();
            std::fs::write(&f.store.storage.disk.path, &image).unwrap();
            std::fs::write(&tmp, incomplete).unwrap();
            let f = f.restart();
            f.call("get_credentials", json!({})).unwrap();
            assert_eq!(
                f.read_root()["omni"]["providers"]["custom"]["apiKey"],
                "kept"
            );
            assert_eq!(std::fs::read(&tmp).unwrap(), incomplete);
            // Complete but unknown data must never be assumed to be truncated.
            let future = br#"{"format":"future","version":42}"#;
            std::fs::write(&tmp, future).unwrap();
            assert!(f.call("get_credentials", json!({})).is_err());
            assert_eq!(std::fs::read(&tmp).unwrap(), future);
        }
    }
}

#[test]
fn context_window_limit_round_trips_validates_and_allows_blank_draft_cleanup() {
    let account = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    let f = Fixture::new("context-window");
    let legacy = f.create("llm", "openai");
    assert!(f.read_root()["providers"]["llm"][&legacy]
        .get("polishContextWindowMinutes")
        .is_none());
    let exported = f
        .host
        .runtime
        .block_on(f.store.export_sync_credentials_readonly())
        .unwrap();
    let legacy_record = exported
        .credentials
        .iter()
        .find(|record| record.namespace == SyncNamespace::Llm && record.channel_id == legacy)
        .unwrap();
    assert!(!legacy_record.accounts.contains_key(account));

    // Works across LLM protocols and provider types, independent of CONFIG_ACCOUNTS.
    let responses = f.create("llm", "custom_responses");
    let messages = f.create("llm", "custom_messages");
    for (id, value) in [(&legacy, "0"), (&responses, "15"), (&messages, "60")] {
        f.put(id, account, value).unwrap();
    }
    f.call(
        "rename_channel",
        json!({"kind":"llm","id":legacy,"name":"Legacy Named"}),
    )
    .unwrap();
    let f = f.restart();
    for (id, expected) in [(&legacy, "0"), (&responses, "15"), (&messages, "60")] {
        assert_eq!(
            f.read_secret(CredentialNamespace::Llm, id, account)
                .as_deref(),
            Some(expected)
        );
    }
    let exported = f
        .host
        .runtime
        .block_on(f.store.export_sync_credentials_readonly())
        .unwrap();
    for (id, expected) in [(&legacy, "0"), (&responses, "15"), (&messages, "60")] {
        let record = exported
            .credentials
            .iter()
            .find(|record| record.namespace == SyncNamespace::Llm && record.channel_id == *id)
            .unwrap();
        assert_eq!(
            record.accounts.get(account).map(String::as_str),
            Some(expected)
        );
    }

    // Invalid values and non-LLM namespaces fail closed without altering stored bytes.
    let before = f.bytes();
    for bad in ["61", "-1", "abc"] {
        assert!(f.put(&legacy, account, bad).is_err());
        assert_eq!(f.bytes(), before);
    }
    for ns in [CredentialNamespace::Asr, CredentialNamespace::Omni] {
        let wrong_key = CredentialKey::new(ns, Some(legacy.clone()), account).unwrap();
        assert!(f
            .host
            .runtime
            .block_on(f.store.write(wrong_key, SecretValue::new("5")))
            .is_err());
        assert_eq!(f.bytes(), before);
    }
    assert!(validate_metadata(&json!({"polishContextWindowMinutes": 42})).is_err());
    assert!(validate_metadata(&json!({})).is_ok());

    // Empty/whitespace writes and remove_credential clear the key back to inherit.
    let key =
        CredentialKey::new(CredentialNamespace::Llm, Some(responses.clone()), account).unwrap();
    f.host
        .runtime
        .block_on(f.store.write(key.clone(), SecretValue::new("   ")))
        .unwrap();
    assert!(f.read_root()["providers"]["llm"][&responses]
        .get("polishContextWindowMinutes")
        .is_none());
    f.put(&responses, account, "12").unwrap();
    f.host
        .runtime
        .block_on(f.store.write(key, SecretValue::new("")))
        .unwrap();
    assert!(f.read_root()["providers"]["llm"][&responses]
        .get("polishContextWindowMinutes")
        .is_none());
    f.call(
        "remove_credential",
        json!({"account":account,"provider":messages}),
    )
    .unwrap();
    assert!(f.read_root()["providers"]["llm"][&messages]
        .get("polishContextWindowMinutes")
        .is_none());

    // Legacy empty strings are not exported as explicit overrides.
    f.store
        .storage
        .mutate(|root| {
            root["providers"]["llm"][&messages]["polishContextWindowMinutes"] = json!("");
            Ok(((), true))
        })
        .unwrap();
    let exported = f
        .host
        .runtime
        .block_on(f.store.export_sync_credentials_readonly())
        .unwrap();
    let messages_record = exported
        .credentials
        .iter()
        .find(|record| record.namespace == SyncNamespace::Llm && record.channel_id == messages)
        .unwrap();
    assert!(!messages_record.accounts.contains_key(account));

    // A blank LLM draft carrying only this default key can still be cleaned up.
    let draft = f
        .call(
            "create_channel",
            json!({"kind":"llm","providerType":"openai","name":""}),
        )
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    f.put(&draft, account, "5").unwrap();
    assert_eq!(
        f.call("delete_channel_if_blank", json!({"kind":"llm","id":draft}))
            .unwrap(),
        true
    );
    assert!(f.read_root()["providers"]["llm"].get(&draft).is_none());

    // Adding a real credential or a name prevents blank cleanup.
    let non_blank = f
        .call(
            "create_channel",
            json!({"kind":"llm","providerType":"openai","name":""}),
        )
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    f.put(&non_blank, account, "5").unwrap();
    f.put(&non_blank, "ark.api_key", "fixture-secret").unwrap();
    assert_eq!(
        f.call(
            "delete_channel_if_blank",
            json!({"kind":"llm","id":non_blank})
        )
        .unwrap(),
        false
    );
    assert_eq!(
        f.call("delete_channel_if_blank", json!({"kind":"llm","id":legacy}))
            .unwrap(),
        false
    );
}

#[test]
fn protected_accounts_survive_restart_and_stay_out_of_provider_exports() {
    let f = Fixture::new("protected-accounts");
    let journal = format!("cloud-sync.e2ee.local.{}", "a".repeat(64));
    let accounts = [
        "sync.device_seed",
        "sync.dav_password",
        "sync.session_token",
        journal.as_str(),
    ];
    let github =
        CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token").unwrap();
    f.host.runtime.block_on(async {
        for name in accounts {
            f.store
                .write_sync_secret(
                    SyncSecretAccount::new(name).unwrap(),
                    SecretValue::new(format!("private:{name}")),
                )
                .await
                .unwrap();
        }
        f.store
            .write(github.clone(), SecretValue::new("private:github"))
            .await
            .unwrap();
    });
    let f = f.restart();
    assert_eq!(f.call("syncStatus", json!({})).unwrap()["mode"], "Disabled");
    assert_eq!(
        f.call("syncResolveConflict", json!({})).unwrap_err(),
        "missing_choice"
    );
    assert!(!f.read_root().to_string().contains("private:"));
    f.host.runtime.block_on(async {
        for name in accounts {
            let account = SyncSecretAccount::new(name).unwrap();
            assert_eq!(
                f.store
                    .read_sync_secret(account.clone())
                    .await
                    .unwrap()
                    .unwrap()
                    .expose_secret(),
                format!("private:{name}")
            );
            if name.starts_with("sync.") {
                for _ in 0..2 {
                    f.store.remove_sync_secret(account.clone()).await.unwrap();
                }
                assert!(f.store.read_sync_secret(account).await.unwrap().is_none());
            }
        }
        assert_eq!(
            f.store.read(github).await.unwrap().unwrap().expose_secret(),
            "private:github"
        );
    });
}

#[test]
fn channel_restore_checks_permit_and_round_trips_accounts() {
    let source = Fixture::new("restore-source");
    let target = Fixture::new("restore-target");
    let id = source.create("llm", "openai");
    source.put(&id, "ark.api_key", "test-secret").unwrap();
    let source_lock = source.gate().try_exclusive().unwrap();
    let target_lock = target.gate().try_exclusive().unwrap();
    source.host.runtime.block_on(async {
        let snapshot = source
            .store
            .export_sync_credentials(&source_lock)
            .await
            .unwrap();
        assert!(target
            .store
            .replace_sync_credentials(snapshot.clone(), &source_lock)
            .await
            .is_err());
        target
            .store
            .replace_sync_credentials(snapshot.clone(), &target_lock)
            .await
            .unwrap();
        assert_eq!(
            target
                .store
                .export_sync_credentials(&target_lock)
                .await
                .unwrap(),
            snapshot
        );
    });
}
