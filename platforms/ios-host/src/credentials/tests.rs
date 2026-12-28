//! In-memory unit & regression tests for iOS credentials, Keychain status
//! classification, cache recovery, legacy migration, and concurrency.
//! Never touches any host Keychain or user data.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use openless_core::local_documents::registry::credential_accounts;
use openless_core::credentials::{
    ChannelKind, ChannelMutation, ChannelMutationResult, ChannelTestSummary, CredentialKey,
    CredentialMetadata, CredentialNamespace, CredentialStore, ProviderSlot, SecretValue,
    SyncChannel, SyncCredentialRecord, SyncCredentials, SyncNamespace, SyncSecretAccount,
    SyncWriteGate,
};
use openless_core::errors::{BackendError, BackendErrorCode};
use openless_core::shared_types::{PipelineMode, UserPreferences};
use openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT;
use serde_json::{json, Value};

use super::storage::{
    classify_delete_status, classify_read_status, classify_write_status, ResilientStorage,
    ERR_SEC_AUTH_FAILED, ERR_SEC_INTERACTION_NOT_ALLOWED, ERR_SEC_MISSING_ENTITLEMENT,
    ERR_SEC_NOT_AVAILABLE, ERR_SEC_READ_ONLY, ERR_SEC_USER_CANCELED,
};
use super::vault::LegacySources;
use super::*;

struct LockedStorage {
    error: BackendError,
}

impl LockedStorage {
    fn locked() -> Self {
        Self {
            error: classify_read_status(ERR_SEC_INTERACTION_NOT_ALLOWED),
        }
    }

    fn platform_25308() -> Self {
        Self {
            error: BackendError::new(
                BackendErrorCode::Platform,
                "credential Keychain read failed (-25308)",
            ),
        }
    }
}

impl VaultStorage for LockedStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Err(self.error.clone())
    }

    fn save(&self, _: &[u8]) -> Result<(), BackendError> {
        panic!("a locked credential vault must never be written")
    }

    fn read_named(&self, _: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Err(self.error.clone())
    }

    fn write_named(&self, _: &str, _: &[u8]) -> Result<(), BackendError> {
        panic!("a locked credential vault must never be written")
    }

    fn remove_named(&self, _: &str) -> Result<(), BackendError> {
        panic!("a locked credential vault must never be written")
    }
}

/// Fault-injectable in-memory `VaultStorage` for verifying recovery, caching,
/// lock-screen errors, and concurrent reads without touching any real Keychain.
#[derive(Default)]
struct FaultyStorage {
    inner: MemoryVaultStorage,
    load_error: Mutex<Option<BackendError>>,
    save_error: Mutex<Option<BackendError>>,
    commit_before_save_error: AtomicBool,
    save_calls: AtomicUsize,
    load_calls: AtomicUsize,
    save_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl FaultyStorage {
    fn set_load_error(&self, err: Option<BackendError>) {
        *self.load_error.lock().unwrap() = err;
    }

    fn set_save_error(&self, err: Option<BackendError>, commit_first: bool) {
        self.commit_before_save_error
            .store(commit_first, Ordering::Release);
        *self.save_error.lock().unwrap() = err;
    }

    fn save_count(&self) -> usize {
        self.save_calls.load(Ordering::Acquire)
    }

    fn load_count(&self) -> usize {
        self.load_calls.load(Ordering::Acquire)
    }
}

impl VaultStorage for FaultyStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        self.load_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(err) = self.load_error.lock().unwrap().clone() {
            return Err(err);
        }
        self.inner.load()
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        self.save_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(hook) = self.save_hook.lock().unwrap().clone() {
            hook();
        }
        if let Some(err) = self.save_error.lock().unwrap().clone() {
            if self.commit_before_save_error.load(Ordering::Acquire) {
                self.inner.save(bytes)?;
            }
            return Err(err);
        }
        self.inner.save(bytes)
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        if let Some(err) = self.load_error.lock().unwrap().clone() {
            return Err(err);
        }
        self.inner.read_named(account)
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        if let Some(err) = self.save_error.lock().unwrap().clone() {
            if self.commit_before_save_error.load(Ordering::Acquire) {
                self.inner.write_named(account, bytes)?;
            }
            return Err(err);
        }
        self.inner.write_named(account, bytes)
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        if let Some(err) = self.save_error.lock().unwrap().clone() {
            return Err(err);
        }
        self.inner.remove_named(account)
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn temp_gate(label: &str) -> (std::path::PathBuf, Arc<SyncWriteGate>) {
    crate::host_filesystem::install();
    let dir = std::env::temp_dir().join(format!(
        "openless-ios-cred-gate-{label}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let gate = SyncWriteGate::open(dir.join("generation.json")).unwrap();
    (dir, gate)
}

#[test]
fn osstatus_classification_separates_locked_unchanged_and_unknown_outcomes() {
    for locked_code in [
        ERR_SEC_INTERACTION_NOT_ALLOWED,
        ERR_SEC_NOT_AVAILABLE,
        ERR_SEC_AUTH_FAILED,
        ERR_SEC_USER_CANCELED,
    ] {
        let read_err = classify_read_status(locked_code);
        assert_eq!(read_err.code, BackendErrorCode::VaultLocked);
        assert!(read_err.retryable);
        assert!(read_err.message.contains(&locked_code.to_string()));

        let write_err = classify_write_status(locked_code);
        assert_eq!(write_err.code, BackendErrorCode::VaultLocked);
        assert!(write_err.retryable);

        let delete_err = classify_delete_status(locked_code);
        assert_eq!(delete_err.code, BackendErrorCode::VaultLocked);
        assert!(delete_err.retryable);
    }

    for unchanged_platform in [ERR_SEC_READ_ONLY, ERR_SEC_MISSING_ENTITLEMENT] {
        let write_err = classify_write_status(unchanged_platform);
        assert_eq!(write_err.code, BackendErrorCode::Platform);
        assert!(!write_err.retryable);
    }

    // Unexpected I/O / internal Keychain errors must surface as OutcomeUnknown
    // on write/delete so cache and sync gate reconcile instead of assuming unchanged.
    let io_write = classify_write_status(-36);
    assert_eq!(io_write.code, BackendErrorCode::OutcomeUnknown);
    assert!(io_write.retryable);
    let io_delete = classify_delete_status(-2070);
    assert_eq!(io_delete.code, BackendErrorCode::OutcomeUnknown);
}

#[test]
fn locked_keychain_error_is_propagated_for_primary_and_shared_vaults() {
    let primary = Arc::new(MemoryVaultStorage::default());
    for (store, shared, expected_code) in [
        (
            Arc::new(LockedStorage::locked()) as Arc<dyn VaultStorage>,
            None,
            BackendErrorCode::VaultLocked,
        ),
        (
            primary.clone() as Arc<dyn VaultStorage>,
            Some(Arc::new(LockedStorage::locked()) as Arc<dyn VaultStorage>),
            BackendErrorCode::VaultLocked,
        ),
        (
            Arc::new(LockedStorage::platform_25308()) as Arc<dyn VaultStorage>,
            None,
            BackendErrorCode::Platform,
        ),
    ] {
        let error = IosCredentialStore::with_storage(store, shared)
            .err()
            .unwrap();
        assert_eq!(error.code, expected_code);
        assert!(error.message.contains("-25308"));
    }
    assert!(primary.load().unwrap().is_none());
}

#[test]
fn unreadable_primary_or_shared_vault_is_never_replaced() {
    for raw in [b"invalid".as_slice(), b"{}".as_slice(), b"".as_slice()] {
        let broken = Arc::new(MemoryVaultStorage::default());
        broken.save(raw).unwrap();
        let primary = Arc::new(MemoryVaultStorage::default());
        assert!(IosCredentialStore::with_storage(broken.clone(), None).is_err());
        assert!(IosCredentialStore::with_storage(primary.clone(), Some(broken.clone())).is_err());
        assert_eq!(broken.load().unwrap().unwrap(), raw);
        assert!(primary.load().unwrap().is_none());
    }
}

#[test]
fn resilient_storage_only_falls_back_on_initial_missing_entitlement_and_never_mid_session() {
    // Disallowed fallback (iOS policy): -34018 always propagates.
    let ios_faulty = Arc::new(FaultyStorage::default());
    ios_faulty.set_load_error(Some(classify_read_status(ERR_SEC_MISSING_ENTITLEMENT)));
    let ios_resilient = ResilientStorage::new(Arc::clone(&ios_faulty), false);
    assert_eq!(
        ios_resilient.load().unwrap_err().code,
        BackendErrorCode::Platform
    );

    // Allowed initial fallback (unsigned macOS): initial -34018 uses volatile storage.
    let unsigned_faulty = Arc::new(FaultyStorage::default());
    unsigned_faulty.set_load_error(Some(classify_read_status(ERR_SEC_MISSING_ENTITLEMENT)));
    let unsigned = ResilientStorage::new(Arc::clone(&unsigned_faulty), true);
    assert!(unsigned.load().unwrap().is_none());
    unsigned.save(b"volatile-ok").unwrap();
    assert_eq!(unsigned.load().unwrap().unwrap(), b"volatile-ok");
    assert!(unsigned_faulty.inner.load().unwrap().is_none());

    // Once native access succeeds, a subsequent -34018 must NEVER switch to empty memory.
    let latched_faulty = Arc::new(FaultyStorage::default());
    latched_faulty.inner.save(b"real-vault").unwrap();
    let latched = ResilientStorage::new(Arc::clone(&latched_faulty), true);
    assert_eq!(latched.load().unwrap().unwrap(), b"real-vault");
    latched_faulty.set_save_error(
        Some(classify_write_status(ERR_SEC_MISSING_ENTITLEMENT)),
        false,
    );
    assert_eq!(
        latched.save(b"new-vault").unwrap_err().code,
        BackendErrorCode::Platform
    );
    latched_faulty.set_save_error(None, false);
    assert_eq!(latched.load().unwrap().unwrap(), b"real-vault");
}

#[test]
fn unknown_fields_in_vault_metadata_and_omni_survive_mutations_and_sync_restore() {
    let storage = Arc::new(MemoryVaultStorage::default());
    let payload = json!({
        "metadata": {
            "channels": {
                "asr": [],
                "llm": [{
                    "id": "openai",
                    "name": "OpenAI",
                    "providerType": "openai",
                    "enabled": true,
                    "order": 0,
                    "lastTest": null
                }]
            },
            "activeProviders": {
                "asr": "apple-speech",
                "llm": "openai",
                "omni": "openai-realtime"
            },
            "revision": 4,
            "futureMetaFlag": { "tier": "pro" }
        },
        "omni_channels": [{
            "id": "openai-realtime",
            "providerType": "openai-realtime",
            "name": "Realtime",
            "enabled": true,
            "order": 0,
            "futureOmniHint": "preserve-me"
        }],
        "values": [
            [
                { "namespace": "asr", "account": "asr.api_key" },
                "legacy-providerless-asr-secret"
            ],
            [
                { "namespace": "application", "account": "app.test_secret" },
                "custom-app-token"
            ],
            [
                { "namespace": "marketplace", "account": MARKETPLACE_GITHUB_TOKEN_ACCOUNT },
                "gho_marketplace_keep"
            ],
            [
                { "namespace": "llm", "providerId": "openai", "account": "ark.api_key" },
                "sk-llm-initial"
            ]
        ],
        "synced_orders": { "llm:openai": 7 },
        "futureTopLevel": ["keep", 42]
    });
    storage
        .save(&serde_json::to_vec(&payload).unwrap())
        .unwrap();

    let store = IosCredentialStore::with_storage(storage.clone(), None).unwrap();
    block_on(store.ensure_local_asr_channels()).unwrap();
    block_on(store.upsert_omni_channel(OmniChannelRecord {
        id: "openai-realtime".into(),
        provider_type: "openai-realtime".into(),
        name: "Realtime Renamed".into(),
        enabled: true,
        order: 2,
    }))
    .unwrap();

    // Perform a sync restore that replaces LLM and Omni provider channels.
    store
        .replace_sync_credentials_inner(SyncCredentials {
            channels: vec![SyncChannel {
                id: "openai-realtime".into(),
                namespace: SyncNamespace::Omni,
                provider_type: "openai-realtime".into(),
                name: "Realtime Synced".into(),
                enabled: true,
                order: 1,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                channel_id: "openai-realtime".into(),
                namespace: SyncNamespace::Omni,
                accounts: BTreeMap::from([("omni.api_key".into(), "sk-omni-restored".into())]),
            }],
        })
        .unwrap();

    // Verify legacy providerless account, application secret, marketplace token,
    // and ALL unknown fields survived intact in serialized storage.
    block_on(async {
        let legacy_asr = store
            .read(CredentialKey::new(CredentialNamespace::Asr, None, "asr.api_key").unwrap())
            .await
            .unwrap()
            .expect("legacy providerless account must survive sync restore");
        assert_eq!(legacy_asr.expose_secret(), "legacy-providerless-asr-secret");

        let app_tok = store
            .read(
                CredentialKey::new(
                    CredentialNamespace::Application,
                    None,
                    "app.test_secret",
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .expect("application token must survive sync restore");
        assert_eq!(app_tok.expose_secret(), "custom-app-token");

        let gh = store
            .read(
                CredentialKey::new(
                    CredentialNamespace::Marketplace,
                    None,
                    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .expect("marketplace token must survive sync restore");
        assert_eq!(gh.expose_secret(), "gho_marketplace_keep");
    });

    let persisted: Value = serde_json::from_slice(&storage.load().unwrap().unwrap()).unwrap();
    assert_eq!(persisted["synced_orders"], json!({ "llm:openai": 7 }));
    assert_eq!(persisted["futureTopLevel"], json!(["keep", 42]));
    assert_eq!(
        persisted["metadata"]["futureMetaFlag"],
        json!({ "tier": "pro" })
    );
    assert_eq!(
        persisted["omni_channels"][0]["futureOmniHint"],
        json!("preserve-me")
    );
}

#[test]
fn legacy_v1_and_developer_migration_preserves_all_identities_and_fails_closed_when_locked() {
    // 1. Fresh v2 upgrade while v1 vault is locked MUST fail closed and write NOTHING.
    let v2_primary = Arc::new(MemoryVaultStorage::default());
    let v2_shared = Arc::new(MemoryVaultStorage::default());
    let locked_v1 = Arc::new(LockedStorage::locked());
    let err = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared.clone()),
        LegacySources {
            primary_fallbacks: vec![locked_v1],
            shared_fallback: None,
        },
    )
    .err()
    .unwrap();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    assert!(v2_primary.load().unwrap().is_none());
    assert!(v2_shared.load().unwrap().is_none());

    // 2. Fresh v2 upgrade while account.v1 is locked MUST fail closed and write NOTHING.
    let locked_v1_shared = Arc::new(LockedStorage::locked());
    let err = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared.clone()),
        LegacySources {
            primary_fallbacks: vec![],
            shared_fallback: Some(locked_v1_shared),
        },
    )
    .err()
    .unwrap();
    assert_eq!(err.code, BackendErrorCode::VaultLocked);
    assert!(v2_primary.load().unwrap().is_none());
    assert!(v2_shared.load().unwrap().is_none());

    // 3. Unlocked upgrade merges v1 developer + v1 standard + account.v1 losslessly
    //    and promotes into v2 primary & v2 shared without keeping duplicate marketplace tokens.
    let v1_dev = Arc::new(MemoryVaultStorage::default());
    v1_dev
        .save(
            &serde_json::to_vec(&json!({
                "metadata": {
                    "channels": {
                        "asr": [{
                            "id": "volc-legacy",
                            "name": "Legacy Volc",
                            "providerType": "volcengine",
                            "enabled": true,
                            "order": 2,
                            "lastTest": null
                        }],
                        "llm": [{
                            "id": "deepseek-dev",
                            "name": "DeepSeek Dev",
                            "providerType": "deepseek",
                            "enabled": true,
                            "order": 0,
                            "lastTest": null
                        }]
                    },
                    "activeProviders": { "asr": "volc-legacy", "llm": "deepseek-dev", "omni": "" },
                    "revision": 3
                },
                "omni_channels": [],
                "values": [
                    [{ "namespace": "llm", "providerId": "deepseek-dev", "account": "ark.api_key" }, "sk-dev-llm"],
                    [{ "namespace": "asr", "providerId": "volc-legacy", "account": "volcengine.app_key" }, "app-k"]
                ],
                "synced_orders": { "asr:volc-legacy": 2 }
            }))
            .unwrap(),
        )
        .unwrap();

    let v1_std = Arc::new(MemoryVaultStorage::default());
    v1_std
        .save(
            &serde_json::to_vec(&json!({
                "metadata": {
                    "channels": { "asr": [], "llm": [] },
                    "activeProviders": { "asr": "", "llm": "", "omni": "omni-std" },
                    "revision": 1
                },
                "omni_channels": [{
                    "id": "omni-std",
                    "providerType": "openai",
                    "name": "Omni Std",
                    "enabled": true,
                    "order": 0
                }],
                "values": [
                    [{ "namespace": "omni", "providerId": "omni-std", "account": "omni.api_key" }, "sk-omni-std"]
                ]
            }))
            .unwrap(),
        )
        .unwrap();

    let v1_shared = Arc::new(MemoryVaultStorage::default());
    v1_shared
        .save(
            &serde_json::to_vec(&vec![(
                CredentialKey::new(
                    CredentialNamespace::Marketplace,
                    None,
                    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                )
                .unwrap(),
                "gho_v1_token".to_owned(),
            )])
            .unwrap(),
        )
        .unwrap();

    let migrated = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared.clone()),
        LegacySources {
            primary_fallbacks: vec![v1_dev.clone(), v1_std.clone()],
            shared_fallback: Some(v1_shared.clone()),
        },
    )
    .unwrap();

    block_on(async {
        assert_eq!(
            migrated.active_provider(ProviderSlot::Asr).await.unwrap(),
            "volc-legacy"
        );
        assert_eq!(
            migrated.active_provider(ProviderSlot::Llm).await.unwrap(),
            "deepseek-dev"
        );
        assert_eq!(
            migrated.active_provider(ProviderSlot::Omni).await.unwrap(),
            "omni-std"
        );
        assert_eq!(
            migrated
                .read(
                    CredentialKey::new(
                        CredentialNamespace::Marketplace,
                        None,
                        MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                    )
                    .unwrap(),
                )
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "gho_v1_token"
        );
        assert_eq!(
            migrated
                .read(
                    CredentialKey::new(
                        CredentialNamespace::Omni,
                        Some("omni-std".into()),
                        "omni.api_key",
                    )
                    .unwrap(),
                )
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "sk-omni-std"
        );
    });

    // Promoted v2 primary must mark `legacy_migrated = true` and omit marketplace secret
    // because v2 shared is authoritative.
    let v2_json: Value = serde_json::from_slice(&v2_primary.load().unwrap().unwrap()).unwrap();
    assert_eq!(v2_json["legacy_migrated"], json!(true));
    assert_eq!(v2_json["synced_orders"], json!({ "asr:volc-legacy": 2 }));
    assert!(
        !v2_primary
            .load()
            .unwrap()
            .unwrap()
            .windows(b"gho_v1_token".len())
            .any(|w| w == b"gho_v1_token"),
        "marketplace token should live in shared account item once promoted"
    );

    // 4. Explicit sign-out writes `[]` to account.v2 and must NEVER resurrect v1 token on reopen.
    block_on(async {
        migrated
            .remove(
                CredentialKey::new(
                    CredentialNamespace::Marketplace,
                    None,
                    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                )
                .unwrap(),
            )
            .await
            .unwrap();
    });
    let reopened = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared.clone()),
        LegacySources {
            primary_fallbacks: vec![v1_dev, v1_std],
            shared_fallback: Some(v1_shared),
        },
    )
    .unwrap();
    block_on(async {
        assert!(reopened
            .read(
                CredentialKey::new(
                    CredentialNamespace::Marketplace,
                    None,
                    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                )
                .unwrap(),
            )
            .await
            .unwrap()
            .is_none());
    });
}

#[test]
fn earlier_v2_vault_survives_locked_legacy_background_boot_then_rescues_after_unlock() {
    // Earlier v2 build wrote auto-seeded local-only ASR channels without `legacy_migrated`.
    let v2_primary = Arc::new(MemoryVaultStorage::default());
    v2_primary
        .save(
            &serde_json::to_vec(&json!({
                "metadata": {
                    "channels": {
                        "asr": [
                            { "id": "apple-speech", "name": "Apple 语音识别", "providerType": "apple-speech", "enabled": true, "order": 0, "lastTest": null },
                            { "id": "ios-sensevoice", "name": "SenseVoice (本机)", "providerType": "sherpa-onnx-local", "enabled": true, "order": 1, "lastTest": null }
                        ],
                        "llm": []
                    },
                    "activeProviders": { "asr": "apple-speech", "llm": "", "omni": "" },
                    "revision": 1
                },
                "omni_channels": [],
                "values": []
            }))
            .unwrap(),
        )
        .unwrap();
    let v2_shared = Arc::new(MemoryVaultStorage::default());

    let v1_faulty = Arc::new(FaultyStorage::default());
    v1_faulty
        .inner
        .save(
            &serde_json::to_vec(&json!({
                "metadata": {
                    "channels": {
                        "asr": [{ "id": "openai-asr", "name": "OpenAI ASR", "providerType": "whisper", "enabled": true, "order": 0, "lastTest": null }],
                        "llm": []
                    },
                    "activeProviders": { "asr": "openai-asr", "llm": "", "omni": "" },
                    "revision": 2
                },
                "omni_channels": [],
                "values": [
                    [{ "namespace": "asr", "providerId": "openai-asr", "account": "asr.api_key" }, "sk-v1-asr"]
                ]
            }))
            .unwrap(),
        )
        .unwrap();
    v1_faulty.set_load_error(Some(classify_read_status(ERR_SEC_INTERACTION_NOT_ALLOWED)));

    // Background locked launch: v2 loads cleanly without failing or marking `legacy_migrated`.
    let locked_boot = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared.clone()),
        LegacySources {
            primary_fallbacks: vec![v1_faulty.clone()],
            shared_fallback: None,
        },
    )
    .unwrap();
    block_on(async {
        assert_eq!(
            locked_boot
                .active_provider(ProviderSlot::Asr)
                .await
                .unwrap(),
            APPLE_SPEECH_CHANNEL_ID
        );
    });

    // After unlock: legacy v1 is rescued automatically on reopen!
    v1_faulty.set_load_error(None);
    let unlocked_boot = IosCredentialStore::with_storage_and_legacy(
        v2_primary.clone(),
        Some(v2_shared),
        LegacySources {
            primary_fallbacks: vec![v1_faulty],
            shared_fallback: None,
        },
    )
    .unwrap();
    block_on(async {
        assert_eq!(
            unlocked_boot
                .active_provider(ProviderSlot::Asr)
                .await
                .unwrap(),
            "openai-asr"
        );
        let key = CredentialKey::new(
            CredentialNamespace::Asr,
            Some("openai-asr".into()),
            "asr.api_key",
        )
        .unwrap();
        assert_eq!(
            unlocked_boot
                .read(key)
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "sk-v1-asr"
        );
    });
}

#[test]
fn outcome_unknown_dirties_cache_reloads_authoritatively_and_fences_sync_gate() {
    let storage = Arc::new(FaultyStorage::default());
    let (gate_dir, gate) = temp_gate("outcome-unknown");
    let store = IosCredentialStore::with_storage(storage.clone(), None).unwrap();
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();

    // Binding the same gate is idempotent; binding a different gate is rejected.
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let (other_dir, other_gate) = temp_gate("other");
    assert_eq!(
        store
            .bind_sync_gate(Arc::clone(&other_gate))
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    let wrong_permit = other_gate.try_exclusive().unwrap();
    block_on(async {
        assert_eq!(
            store
                .export_sync_credentials(&wrong_permit)
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidState
        );
        assert_eq!(
            store
                .replace_sync_credentials(
                    SyncCredentials {
                        channels: vec![],
                        credentials: vec![],
                    },
                    &wrong_permit,
                )
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::InvalidState
        );
    });
    drop(wrong_permit);
    let _ = std::fs::remove_dir_all(other_dir);

    let key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("openai".into()),
        "ark.api_key",
    )
    .unwrap();
    block_on(store.write(key.clone(), SecretValue::new("sk-initial"))).unwrap();
    assert!(!gate.recovery_required().unwrap());

    // 1. Guaranteed-unchanged VaultLocked write error must keep gate clean and cache intact.
    storage.set_save_error(
        Some(classify_write_status(ERR_SEC_INTERACTION_NOT_ALLOWED)),
        false,
    );
    let locked_err =
        block_on(store.write(key.clone(), SecretValue::new("sk-blocked"))).unwrap_err();
    assert_eq!(locked_err.code, BackendErrorCode::VaultLocked);
    assert!(!gate.recovery_required().unwrap());
    assert_eq!(
        block_on(store.read(key.clone()))
            .unwrap()
            .unwrap()
            .expose_secret(),
        "sk-initial"
    );

    // 2. OutcomeUnknown write that actually committed in Keychain must:
    //    - fence SyncWriteGate (recovery_required == true)
    //    - mark cache dirty so subsequent read fails closed while locked
    //    - reload the committed Keychain value once Keychain becomes readable again.
    storage.set_save_error(Some(classify_write_status(-36)), true);
    let unknown_err =
        block_on(store.write(key.clone(), SecretValue::new("sk-committed-uncertain"))).unwrap_err();
    assert_eq!(unknown_err.code, BackendErrorCode::OutcomeUnknown);
    assert!(gate.recovery_required().unwrap());

    storage.set_save_error(None, false);
    storage.set_load_error(Some(classify_read_status(ERR_SEC_INTERACTION_NOT_ALLOWED)));
    assert_eq!(
        block_on(store.read(key.clone())).unwrap_err().code,
        BackendErrorCode::VaultLocked
    );

    storage.set_load_error(None);
    let reloads_before = storage.load_count();
    let recovered = block_on(store.read(key)).unwrap().unwrap();
    assert_eq!(recovered.expose_secret(), "sk-committed-uncertain");
    assert_eq!(storage.load_count(), reloads_before + 1);

    let _ = std::fs::remove_dir_all(gate_dir);
}

#[test]
fn channel_delete_removes_orphaned_secrets_and_noop_mutations_avoid_writes() {
    let storage = Arc::new(FaultyStorage::default());
    let (gate_dir, gate) = temp_gate("delete-cleanup");
    let store = IosCredentialStore::with_storage(storage.clone(), None).unwrap();
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();

    block_on(async {
        let created = store
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".into(),
                name: "Primary".into(),
            })
            .await
            .unwrap();
        let id = match created {
            ChannelMutationResult::Created(id) => id,
            other => panic!("unexpected result: {other:?}"),
        };
        let key =
            CredentialKey::new(CredentialNamespace::Llm, Some(id.clone()), "ark.api_key").unwrap();
        store
            .write(key.clone(), SecretValue::new("sk-secret-1"))
            .await
            .unwrap();

        let saves_before_noop = storage.save_count();
        let gen_before_noop = gate.generation().unwrap();
        // Writing the exact same value or DeleteIfBlank on a non-blank channel must not write.
        store
            .write(key.clone(), SecretValue::new("sk-secret-1"))
            .await
            .unwrap();
        let blank_res = store
            .mutate_channel(ChannelMutation::DeleteIfBlank {
                kind: ChannelKind::Llm,
                id: id.clone(),
            })
            .await
            .unwrap();
        assert_eq!(blank_res, ChannelMutationResult::DeletedIfBlank(false));
        assert_eq!(storage.save_count(), saves_before_noop);
        assert_eq!(gate.generation().unwrap(), gen_before_noop);

        // Deleting the channel must atomically wipe its secrets so recreating the
        // same channel ID never resurrects stale credentials.
        store
            .mutate_channel(ChannelMutation::Delete {
                kind: ChannelKind::Llm,
                id: id.clone(),
            })
            .await
            .unwrap();
        assert!(store.read(key.clone()).await.unwrap().is_none());

        let recreated = store
            .mutate_channel(ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai".into(),
                name: "Fresh".into(),
            })
            .await
            .unwrap();
        assert_eq!(recreated, ChannelMutationResult::Created(id));
        assert!(store.read(key).await.unwrap().is_none());
    });

    let _ = std::fs::remove_dir_all(gate_dir);
}

#[test]
fn desktop_local_restore_keeps_apple_active_and_discards_foreign_secrets() {
    assert!(document::is_foreign_local_asr_channel(
        "local-whisper",
        "local-whisper"
    ));
    assert!(!document::is_foreign_local_asr_channel(
        APPLE_SPEECH_CHANNEL_ID,
        APPLE_SPEECH_PROVIDER_TYPE
    ));
    let store = IosCredentialStore::in_memory().unwrap();
    let namespace = SyncNamespace::Asr;
    let id = "local-whisper".to_owned();
    store
        .replace_sync_credentials_inner(SyncCredentials {
            channels: vec![SyncChannel {
                namespace,
                id: id.clone(),
                provider_type: id.clone(),
                name: id.clone(),
                enabled: true,
                order: 12,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                namespace,
                channel_id: id,
                accounts: BTreeMap::from([(
                    credential_accounts(namespace)[0].to_owned(),
                    "test".into(),
                )]),
            }],
        })
        .unwrap();
    store
        .vault
        .read_document_checked(|doc| {
            assert_eq!(
                doc.metadata.inner().active_provider(ProviderSlot::Asr),
                APPLE_SPEECH_CHANNEL_ID
            );
            assert_eq!(doc.metadata.inner().raw_channels(ChannelKind::Asr).len(), 2);
            assert!(doc.values.is_empty());
        })
        .unwrap();
}

#[test]
fn sync_restore_preserves_local_sensevoice_selection_and_local_channel_records() {
    let store = IosCredentialStore::in_memory().unwrap();
    block_on(store.ensure_local_asr_channels()).unwrap();
    block_on(async {
        store
            .set_active_provider(ProviderSlot::Asr, IOS_SENSEVOICE_CHANNEL_ID.into())
            .await
            .unwrap();
        store
            .mutate_channel(ChannelMutation::RecordTest {
                kind: ChannelKind::Asr,
                id: IOS_SENSEVOICE_CHANNEL_ID.into(),
                ok: true,
                latency_ms: Some(42),
                at: 1_700_000_000,
                error: None,
            })
            .await
            .unwrap();
    });

    // Remote snapshot has only a foreign desktop-local ASR; local SenseVoice selection
    // and its test summary must survive intact.
    store
        .replace_sync_credentials_inner(SyncCredentials {
            channels: vec![SyncChannel {
                namespace: SyncNamespace::Asr,
                id: "local-qwen3-mlx".into(),
                provider_type: "local-qwen3-mlx".into(),
                name: "Mac Local".into(),
                enabled: true,
                order: 0,
                active: true,
                configuration: BTreeMap::new(),
            }],
            credentials: vec![SyncCredentialRecord {
                namespace: SyncNamespace::Asr,
                channel_id: "local-qwen3-mlx".into(),
                accounts: BTreeMap::new(),
            }],
        })
        .unwrap();

    block_on(async {
        assert_eq!(
            store.active_provider(ProviderSlot::Asr).await.unwrap(),
            IOS_SENSEVOICE_CHANNEL_ID
        );
        let channels = store.list_channels(ChannelKind::Asr).await.unwrap();
        let sv = channels
            .iter()
            .find(|c| c.id == IOS_SENSEVOICE_CHANNEL_ID)
            .unwrap();
        assert_eq!(
            sv.last_test,
            Some(ChannelTestSummary {
                ok: true,
                latency_ms: Some(42),
                at: 1_700_000_000,
                error: None,
            })
        );
    });
}

#[test]
fn restored_status_uses_the_enabled_channel_protocol_and_never_resurrects_apple() {
    let mut doc = document::VaultDocument::empty_migrated();
    for enabled in [true, false] {
        doc.metadata.replace_inner(CredentialMetadata::from_parts(
            vec![openless_core::ChannelSummary {
                id: "old-cloud-id".into(),
                name: "Speech".into(),
                provider_type: APPLE_SPEECH_PROVIDER_TYPE.into(),
                enabled,
                order: 2,
                last_test: None,
            }],
            vec![],
            "stale",
            "",
            "",
            1,
        ));
        let prefs = UserPreferences {
            active_asr_provider: APPLE_SPEECH_CHANNEL_ID.into(),
            ..UserPreferences::default()
        };
        let status = document::compute_status(&doc, &prefs);
        assert_eq!(status.asr_configured, enabled);
        assert_eq!(
            status.active_asr_provider,
            if enabled {
                APPLE_SPEECH_PROVIDER_TYPE
            } else {
                ""
            }
        );
    }
}

#[test]
fn status_reports_pipeline_mode_and_gates_omni_and_disabled_channels() {
    let store = IosCredentialStore::in_memory().unwrap();
    block_on(async {
        store
            .upsert_omni_channel(OmniChannelRecord {
                id: "openai-realtime".into(),
                provider_type: "openai-realtime".into(),
                name: "Realtime".into(),
                enabled: true,
                order: 0,
            })
            .await
            .unwrap();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Omni,
                    Some("openai-realtime".into()),
                    "omni.api_key",
                )
                .unwrap(),
                SecretValue::new("sk-omni"),
            )
            .await
            .unwrap();
        store
            .write(
                CredentialKey::new(
                    CredentialNamespace::Omni,
                    Some("openai-realtime".into()),
                    "omni.model",
                )
                .unwrap(),
                SecretValue::new("gpt-realtime-2.1"),
            )
            .await
            .unwrap();
        store
            .set_active_provider(ProviderSlot::Omni, "openai-realtime".into())
            .await
            .unwrap();

        let trad_prefs = UserPreferences::default();
        let trad_status = store.status(trad_prefs).await.unwrap();
        assert_eq!(trad_status.pipeline_mode, PipelineMode::Traditional);
        assert!(!trad_status.omni_configured);

        let multi_prefs = UserPreferences {
            pipeline_mode: PipelineMode::Multimodal,
            multimodal_pipeline_enabled: true,
            ..UserPreferences::default()
        };
        let multi_status = store.status(multi_prefs.clone()).await.unwrap();
        assert_eq!(multi_status.pipeline_mode, PipelineMode::Multimodal);
        assert!(multi_status.omni_configured);

        let options = CredentialKey::new(
            CredentialNamespace::Omni,
            Some("openai-realtime".into()),
            openless_core::credentials::OMNI_REALTIME_OPTIONS_ACCOUNT,
        )
        .unwrap();
        for (raw, ready) in [
            (r#"{"authMode":"unknown"}"#.to_owned(), false),
            (" ".repeat(8_192), true),
            (" ".repeat(8_193), false),
        ] {
            store
                .write(options.clone(), SecretValue::new(raw.clone()))
                .await
                .unwrap();
            let status = store.status(multi_prefs.clone()).await.unwrap();
            assert_eq!(
                status.omni_configured,
                ready,
                "options length {}",
                raw.len()
            );
            let saved = store.read(options.clone()).await.unwrap().unwrap();
            assert_eq!(saved.expose_secret(), raw);
        }
        store.remove(options).await.unwrap();
        assert!(store.status(multi_prefs).await.unwrap().omni_configured);
    });
}

#[test]
fn sync_secret_rejects_invalid_utf8_and_clears_legacy_v1_copy_without_resurrection() {
    let storage = Arc::new(MemoryVaultStorage::default());
    let account =
        SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
    // Seed a legacy v1 copy inside VaultDocument.values.
    let v1_doc = json!({
        "metadata": CredentialMetadata::default(),
        "omni_channels": [],
        "values": [
            [{ "namespace": "application", "account": account.as_str() }, "legacy-v1-sync-key"]
        ]
    });
    storage.save(&serde_json::to_vec(&v1_doc).unwrap()).unwrap();

    let store = IosCredentialStore::with_storage(storage.clone(), None).unwrap();
    block_on(async {
        // Reads legacy v1 sync key when dedicated item is absent.
        let read = store
            .read_sync_secret(account.clone())
            .await
            .unwrap()
            .expect("legacy sync key fallback");
        assert_eq!(read.expose_secret(), "legacy-v1-sync-key");

        // Removing the sync key deletes BOTH dedicated and legacy copies so it cannot resurrect.
        store.remove_sync_secret(account.clone()).await.unwrap();
        assert!(store
            .read_sync_secret(account.clone())
            .await
            .unwrap()
            .is_none());

        // Corrupt non-UTF-8 bytes in dedicated Keychain item must error, never return Ok(None).
        storage
            .write_named(account.as_str(), &[0xff, 0xfe])
            .unwrap();
        assert_eq!(
            store
                .read_sync_secret(account.clone())
                .await
                .unwrap_err()
                .code,
            BackendErrorCode::Persistence
        );

        // Overwriting repairs dedicated item cleanly.
        store
            .write_sync_secret(account.clone(), SecretValue::new("fresh-sync-key"))
            .await
            .unwrap();
        assert_eq!(
            store
                .read_sync_secret(account)
                .await
                .unwrap()
                .unwrap()
                .expose_secret(),
            "fresh-sync-key"
        );
    });
}

#[test]
fn background_reads_do_not_block_on_inflight_keychain_writes() {
    let storage = Arc::new(FaultyStorage::default());
    let store = Arc::new(IosCredentialStore::with_storage(storage.clone(), None).unwrap());
    let existing_key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("openai".into()),
        "ark.endpoint",
    )
    .unwrap();
    block_on(store.write(
        existing_key.clone(),
        SecretValue::new("https://api.openai.com/v1"),
    ))
    .unwrap();

    let entered_save = Arc::new(Barrier::new(2));
    let release_save = Arc::new(Barrier::new(2));
    let hook_enter = Arc::clone(&entered_save);
    let hook_release = Arc::clone(&release_save);
    *storage.save_hook.lock().unwrap() = Some(Arc::new(move || {
        hook_enter.wait();
        hook_release.wait();
    }));

    let writer_store = Arc::clone(&store);
    let writer = std::thread::spawn(move || {
        let key = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("openai".into()),
            "ark.api_key",
        )
        .unwrap();
        block_on(writer_store.write(key, SecretValue::new("sk-slow-write"))).unwrap();
    });

    // Wait until writer is actively blocked inside storage.save().
    entered_save.wait();

    // Concurrent background reads must complete immediately without blocking on save().
    assert_eq!(
        store.selected_endpoint(ProviderSlot::Llm, "openai"),
        Some("https://api.openai.com/v1".into())
    );
    assert_eq!(
        block_on(store.read(existing_key))
            .unwrap()
            .unwrap()
            .expose_secret(),
        "https://api.openai.com/v1"
    );

    release_save.wait();
    writer.join().unwrap();
}

#[test]
fn marketplace_write_never_drops_primary_changes_and_scrubs_legacy_primary_copy() {
    let primary = Arc::new(MemoryVaultStorage::default());
    let shared = Arc::new(MemoryVaultStorage::default());
    // Seed a legacy vault where the GitHub token lived inside primary while shared was absent.
    primary
        .save(
            &serde_json::to_vec(&json!({
                "metadata": CredentialMetadata::default(),
                "omni_channels": [],
                "values": [
                    [{ "namespace": "marketplace", "account": MARKETPLACE_GITHUB_TOKEN_ACCOUNT }, "gho_legacy_in_primary"]
                ],
                "legacy_migrated": true
            }))
            .unwrap(),
        )
        .unwrap();

    let store = IosCredentialStore::with_storage(primary.clone(), Some(shared.clone())).unwrap();
    // Opening promoted the legacy marketplace token to `shared` without losing it.
    assert!(shared.load().unwrap().is_some());

    // Editing a provider key keeps the marketplace token intact in `shared` and strips it from `primary`.
    let llm_key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("openai".into()),
        "ark.api_key",
    )
    .unwrap();
    block_on(store.write(llm_key, SecretValue::new("sk-llm"))).unwrap();
    let primary_bytes = primary.load().unwrap().unwrap();
    assert!(
        !primary_bytes
            .windows(b"gho_legacy_in_primary".len())
            .any(|w| w == b"gho_legacy_in_primary"),
        "primary vault must not retain duplicate marketplace secret once shared is authoritative"
    );
    assert_eq!(
        block_on(
            store.read(
                CredentialKey::new(
                    CredentialNamespace::Marketplace,
                    None,
                    MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
                )
                .unwrap()
            )
        )
        .unwrap()
        .unwrap()
        .expose_secret(),
        "gho_legacy_in_primary"
    );
}

#[test]
fn webdav_secrets_are_dedicated_idempotent_and_never_projected() {
    let storage = Arc::new(MemoryVaultStorage::default());
    let store = IosCredentialStore::with_storage(storage.clone(), None).unwrap();
    block_on(async {
        let accounts = ["sync.device_seed", "sync.dav_password", "sync.session_token"];
        for name in accounts {
            let key = SyncSecretAccount::new(name).unwrap();
            let value = format!(" opaque:{name}\0密钥 ");
            store.write_sync_secret(key.clone(), SecretValue::new(&value)).await.unwrap();
            assert_eq!(storage.read_named(name).unwrap().unwrap(), value.as_bytes());
            assert_eq!(store.read_sync_secret(key.clone()).await.unwrap().unwrap().expose_secret(), value);
            assert!(!String::from_utf8_lossy(&storage.load().unwrap().unwrap_or_default()).contains(name));
            let exported = store.export_sync_credentials_readonly().await.unwrap();
            assert!(exported.credentials.iter().all(|row| !row.accounts.contains_key(name)));
            store.remove_sync_secret(key.clone()).await.unwrap();
            store.remove_sync_secret(key.clone()).await.unwrap();
            assert!(store.read_sync_secret(key).await.unwrap().is_none());
        }
        for invalid in ["sync.device_seed.extra", "sync.dav_password ", "github.oauth_token", "sync.session_TOKEN"] {
            assert!(SyncSecretAccount::new(invalid).is_err());
        }
        assert!(SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "A".repeat(64))).is_err());
    });
}
