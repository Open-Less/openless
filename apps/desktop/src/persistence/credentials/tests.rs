use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use openless_core::credentials::{ChangeOrigin, SyncWriteGate};
use openless_core::{
    BackendErrorCode, ChannelKind, CredentialKey, CredentialNamespace, CredentialStore,
    ProviderSlot,
};
use parking_lot::Mutex;

use super::accounts::{
    apply_credential_metadata, channel_has_secrets, configuration_snapshot_with,
    credential_metadata, llm_context_window, llm_extra_headers_json, llm_temperature_string,
    lookup_account, lookup_marketplace_github_token, lookup_omni_account, omni_extra_headers,
    omni_extra_headers_json, omni_realtime_options_json, omni_temperature_string,
    parse_extra_headers_json, parse_llm_temperature, parse_omni_extra_headers_for_provider,
    parse_omni_extra_headers_for_type, parse_omni_realtime_options,
    set_llm_context_window_for_provider_in_root, set_llm_extra_headers_for_provider_in_root,
    set_llm_temperature_for_provider_in_root, set_omni_realtime_options_in_root, write_account,
    write_marketplace_github_token, write_omni_account,
};
use super::schema::{
    channel_provider_type, clean_credentials, migrate_channels, ChannelMeta, ChannelTest,
    CredentialAccount, CredsAsrEntry, CredsLlmEntry, CredsOmni, CredsOmniEntry, CredsRoot,
    MarketplaceGithubToken, CHANNELS_SCHEMA_VERSION,
};
use super::storage::{
    chunk_account, chunk_json_payload, classify_storage_head, decode_single_credentials,
    load_desktop_credentials_readonly_with, load_keyring_credentials_with, read_chunk_manifest,
    read_legacy_credentials_file_checked, redacted_vault_error_message,
    save_chunked_credentials_with, sync_capture_read_error_code, CredsChunkManifest,
    VaultCommitFailure, KEYRING_CHUNK_MAX_UTF16_UNITS, KEYRING_CREDENTIALS_ACCOUNT,
    KEYRING_CREDENTIALS_CHUNK_PREFIX, KEYRING_SINGLE_CREDENTIALS_ACCOUNT,
    MACOS_LOCAL_SYNC_KEYS_FIELD,
};
use super::sync::{
    apply_sync_credentials_root, capture_sync_credentials_with, export_sync_credentials_root,
    install_sync_write_gate,
};
use super::worker::{submit_blocking_test_job, CredentialWorker};
use super::{
    clear_vault_read_error, credentials_cache, finish_credential_write,
    load_credentials_for_sync_binding_with, load_credentials_readonly_into_cache_with,
    invalidate_marketplace_token_process_local, marketplace_token_is_rejected, mutate_credentials_with,
    record_vault_read_failure, remove_marketplace_token_with, set_marketplace_token_with,
    store_credentials_cache, CredentialsVault,
};

/// Serialize tests that mutate process-global credential cache / read-error state.
static GLOBAL_CACHE_TEST_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();

fn lock_global_cache_for_test() -> parking_lot::MutexGuard<'static, ()> {
    let guard = GLOBAL_CACHE_TEST_LOCK.get_or_init(|| Mutex::new(())).lock();
    reset_credentials_cache_for_tests();
    guard
}

fn reset_credentials_cache_for_tests() {
    *credentials_cache().lock() = Default::default();
    clear_vault_read_error();
}

struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        crate::filesystem::install();
        let path = std::env::temp_dir().join(format!(
            "openless-vault-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root_with_secret(value: &str) -> CredsRoot {
    let mut root = CredsRoot {
        version: CHANNELS_SCHEMA_VERSION,
        ..Default::default()
    };
    root.active.asr = "stable-channel".into();
    root.providers.asr.insert(
        "stable-channel".into(),
        CredsAsrEntry {
            channel: ChannelMeta {
                providerType: Some("openai-compatible".into()),
                order: Some(0),
                enabled: true,
                lastTest: None,
            },
            apiKey: Some(value.into()),
            ..Default::default()
        },
    );
    root
}

fn installed_chunks(json: &str, generation: Option<&str>) -> HashMap<String, String> {
    let chunks = chunk_json_payload(json);
    let manifest = CredsChunkManifest {
        openless_credentials_storage: "chunked".into(),
        version: 1,
        generation: generation.map(str::to_string),
        chunks: chunks.len(),
    };
    let mut values = HashMap::from([(
        KEYRING_CREDENTIALS_ACCOUNT.into(),
        serde_json::to_string(&manifest).unwrap(),
    )]);
    for (i, part) in chunks.into_iter().enumerate() {
        values.insert(chunk_account(generation, i), part);
    }
    values
}

fn read_chunked_root(values: &RefCell<HashMap<String, String>>) -> CredsRoot {
    load_keyring_credentials_with(
        |key| Ok(values.borrow().get(key).cloned()),
        |_, _| panic!("reader must not write"),
        false,
        |_| {},
    )
    .unwrap()
    .unwrap()
}

// =========================================================================
// 1. Non-blocking worker, warm cache & concurrency regressions
// =========================================================================

#[test]
fn warm_cache_reads_never_block_behind_stalled_worker() {
    let _guard = lock_global_cache_for_test();
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
        .block_on(check_warm_cache());
}

async fn check_warm_cache() {
    let mut root = root_with_secret("warm-asr-key");
    root.active.llm = "llm-chan".into();
    root.providers.llm.insert(
        "llm-chan".into(),
        CredsLlmEntry {
            channel: ChannelMeta {
                providerType: Some("openai".into()),
                order: Some(0),
                enabled: true,
                lastTest: None,
            },
            apiKey: Some("warm-llm-key".into()),
            model: Some("gpt-4o-mini".into()),
            temperature: Some(0.35),
            extraHeaders: Some(HashMap::from([
                ("x-b".into(), "2".into()),
                ("x-a".into(), "1".into()),
            ])),
            ..Default::default()
        },
    );
    store_credentials_cache(&root);

    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    submit_blocking_test_job(&super::CREDENTIAL_WORKER, move || {
        entered_tx.send(()).unwrap();
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
    })
    .unwrap();
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let store = crate::credential_store::SystemCredentialStore::new(
        None,
        std::sync::Arc::new(openless_core::TokioTaskSpawner),
    );
    let started = Instant::now();
    let asr_channels = store.list_channels(ChannelKind::Asr).await.unwrap();
    assert_eq!(asr_channels.len(), 1);
    assert_eq!(
        store.active_provider(ProviderSlot::Asr).await.unwrap(),
        "stable-channel"
    );
    let key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some("stable-channel".into()),
        "asr.api_key",
    )
    .unwrap();
    assert_eq!(
        store
            .read(key)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "warm-asr-key"
    );
    let headers_key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("llm-chan".into()),
        openless_core::credentials::LLM_EXTRA_HEADERS_ACCOUNT,
    )
    .unwrap();
    assert_eq!(
        store
            .read(headers_key)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        r#"{"x-a":"1","x-b":"2"}"#
    );
    let temp_key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some("llm-chan".into()),
        openless_core::credentials::LLM_TEMPERATURE_ACCOUNT,
    )
    .unwrap();
    assert_eq!(
        store
            .read(temp_key)
            .await
            .unwrap()
            .unwrap()
            .expose_secret(),
        "0.35"
    );
    let status = store
        .status(crate::types::UserPreferences::default_for_profile(
            &crate::build_identity::platform_profile(),
        ))
        .await
        .unwrap();
    assert_eq!(status.active_asr_provider, "openai-compatible");
    assert_eq!(status.active_llm_provider, "openai");
    assert!(status.llm_configured);
    assert!(
        crate::credential_store::sync_active_asr_provider_to_vault("stable-channel").is_ok(),
        "matching active ASR must return immediately without touching blocked worker"
    );
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "warm dictation/settings reads must not wait for blocked native vault worker"
    );

    release_tx.send(()).unwrap();
    reset_credentials_cache_for_tests();
}

#[tokio::test]
async fn worker_distinguishes_precommit_vs_inflight_timeout_and_bounds_queue() {
    let worker = Arc::new(CredentialWorker::new("test-cred-worker"));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let late_invalidated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let late_flag = Arc::clone(&late_invalidated);
    let sequence = Arc::new(Mutex::new(Vec::<u8>::new()));
    let seq1 = Arc::clone(&sequence);

    let inflight = worker.run_async(Instant::now() + Duration::from_millis(120), move |request| {
        request.commit(
            || {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                seq1.lock().push(1);
                Ok(())
            },
            || {
                late_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            },
        )
    });
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // Caller times out while irreversible commit is in flight -> OutcomeUnknown.
    let err = inflight.await.unwrap_err();
    let backend = err.downcast_ref::<openless_core::BackendError>().unwrap();
    assert_eq!(backend.code, BackendErrorCode::OutcomeUnknown);
    assert!(!backend.retryable);

    // Queued writer expiring BEFORE commit must never execute its write.
    let seq2 = Arc::clone(&sequence);
    let precommit_err = worker
        .run_async(Instant::now() + Duration::from_millis(40), move |request| {
            request.commit(
                || {
                    seq2.lock().push(2);
                    Ok(())
                },
                || {},
            )
        })
        .await
        .unwrap_err();
    let backend = precommit_err
        .downcast_ref::<openless_core::BackendError>()
        .unwrap();
    assert_eq!(backend.code, BackendErrorCode::Persistence);
    assert!(backend.retryable);

    // Release the stuck writer; late completion triggers cache invalidation hook.
    release_tx.send(()).unwrap();
    let seq3 = Arc::clone(&sequence);
    worker
        .run_async(Instant::now() + Duration::from_secs(2), move |request| {
            request.commit(
                || {
                    seq3.lock().push(3);
                    Ok(())
                },
                || {},
            )
        })
        .await
        .unwrap();
    assert!(late_invalidated.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(*sequence.lock(), vec![1, 3]);

    // Queue saturation fails fast with Busy instead of hanging.
    let (sat_enter_tx, sat_enter_rx) = mpsc::channel();
    let (sat_release_tx, sat_release_rx) = mpsc::channel();
    submit_blocking_test_job(&worker, move || {
        sat_enter_tx.send(()).unwrap();
        let _ = sat_release_rx.recv_timeout(Duration::from_secs(5));
    })
    .unwrap();
    sat_enter_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    for _ in 0..64 {
        submit_blocking_test_job(&worker, || ()).unwrap();
    }
    let full_err = worker
        .run_async(Instant::now() + Duration::from_secs(2), |_| Ok(()))
        .await
        .unwrap_err();
    let backend = full_err
        .downcast_ref::<openless_core::BackendError>()
        .unwrap();
    assert_eq!(backend.code, BackendErrorCode::Busy);
    assert!(backend.retryable);
    sat_release_tx.send(()).unwrap();
}

// =========================================================================
// 2. Read-error overwrite protection & write-failure cache state
// =========================================================================

#[test]
fn corrupt_legacy_file_is_an_error_never_silently_treated_as_empty() {
    let temp = Temporary::new();
    let missing = temp.0.join("does-not-exist.json");
    assert!(read_legacy_credentials_file_checked(&missing)
        .unwrap()
        .is_none());

    let corrupt = temp.0.join("credentials.json");
    std::fs::write(&corrupt, r#"{"version":"secret-canary-should-not-leak"}"#).unwrap();
    let error = read_legacy_credentials_file_checked(&corrupt).unwrap_err();
    let rendered = format!("{error:#}");
    assert!(!rendered.contains("secret-canary-should-not-leak"));
    assert!(!rendered.contains(&corrupt.display().to_string()));
    assert_eq!(
        redacted_vault_error_message(&error),
        "credential payload could not be decoded"
    );
}

#[test]
fn unknown_publication_drops_cache_while_unchanged_preserves_cache() {
    let _guard = lock_global_cache_for_test();
    let old = root_with_secret("old");
    let new = root_with_secret("new");
    store_credentials_cache(&old);

    assert!(finish_credential_write(&new, Err(VaultCommitFailure::Unchanged.into())).is_err());
    assert_eq!(
        credentials_cache().lock().root.as_ref().unwrap().providers.asr["stable-channel"]
            .apiKey
            .as_deref(),
        Some("old")
    );

    assert!(finish_credential_write(&new, Err(VaultCommitFailure::Unknown.into())).is_err());
    assert!(credentials_cache().lock().root.is_none());

    // Any unclassified error also drops cache conservatively.
    store_credentials_cache(&old);
    assert!(finish_credential_write(&new, Err(anyhow!("unclassified failure"))).is_err());
    assert!(credentials_cache().lock().root.is_none());

    reset_credentials_cache_for_tests();
}

#[test]
fn readonly_warm_cache_retries_denial_and_only_real_read_clears_failure() {
    let _guard = lock_global_cache_for_test();
    let failure = load_credentials_readonly_into_cache_with(|| {
        Err(anyhow!("fixture native access denied"))
    })
    .unwrap_err();
    assert!(failure.to_string().contains("fixture native access denied"));
    assert!(credentials_cache().lock().root.is_none());
    let recorded = CredentialsVault::last_read_error().unwrap();
    assert!(!recorded.contains("fixture native access denied"));

    credentials_cache().lock().root = Some(Arc::new(root_with_secret("fixture-cached")));
    let cached = load_credentials_readonly_into_cache_with(|| panic!("must use cache")).unwrap();
    assert_eq!(
        cached.providers.asr["stable-channel"].apiKey.as_deref(),
        Some("fixture-cached")
    );
    assert_eq!(
        CredentialsVault::last_read_error().as_deref(),
        Some(recorded.as_str())
    );

    credentials_cache().lock().root = None;
    let loaded =
        load_credentials_readonly_into_cache_with(|| Ok(root_with_secret("fixture-retry-ok")))
            .unwrap();
    assert_eq!(
        loaded.providers.asr["stable-channel"].apiKey.as_deref(),
        Some("fixture-retry-ok")
    );
    assert!(credentials_cache().lock().root.is_some());
    assert!(CredentialsVault::last_read_error().is_none());
    reset_credentials_cache_for_tests();
}

#[test]
fn failed_revocation_after_concurrent_login_keeps_oauth_unusable() {
    let _guard = lock_global_cache_for_test();
    let root = Arc::new(Mutex::new(root_with_secret("provider-only")));
    store_credentials_cache(&root.lock());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let login_root = root.clone();
    let submitted_at = credentials_cache().lock().revocation;
    let login = std::thread::spawn(move || {
        set_marketplace_token_with(
            submitted_at, None,
            "new-oauth",
            || Ok(login_root.lock().clone()),
            |next| {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                *login_root.lock() = next.clone();
                store_credentials_cache(next);
                Ok(())
            },
        )
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let revoke = std::thread::spawn(move || {
        invalidate_marketplace_token_process_local();
        remove_marketplace_token_with(
            None,
            || Ok(root.lock().clone()),
            |_| Err(VaultCommitFailure::Unchanged.into()),
        )
    });
    let start = Instant::now();
    while !marketplace_token_is_rejected() && start.elapsed() < Duration::from_secs(5) {
        std::thread::yield_now();
    }
    let saw_revocation = marketplace_token_is_rejected();
    release_tx.send(()).unwrap();
    login.join().unwrap().unwrap();
    assert!(revoke.join().unwrap().is_err());
    assert!(saw_revocation);
    assert!(marketplace_token_is_rejected());
    assert!(credentials_cache()
        .lock().root
        .as_ref()
        .and_then(|r| lookup_marketplace_github_token(r))
        .is_none());
    reset_credentials_cache_for_tests();
}

// =========================================================================
// 3. credentials.v1, Windows CredMan shards, power-loss & unknown fields
// =========================================================================

#[test]
fn protected_sync_accounts_are_separate_from_marketplace_login_and_recovery() {
    use openless_core::credentials::SyncSecretAccount;
    let login = CredentialKey::new(CredentialNamespace::Marketplace, None, "github.oauth_token")
        .expect("Marketplace owns the GitHub token");
    assert!(SyncSecretAccount::new(login.account.as_str()).is_err());
    for name in ["sync.device_seed", "sync.dav_password", "sync.session_token"] {
        let account = SyncSecretAccount::new(name).unwrap();
        assert!(super::sync::is_replaceable_secret(&account));
        let raw = openless_core::SecretValue::new("  opaque value\n");
        assert!(super::sync::validate_sync_key(&account, &raw).is_ok());
    }
    let local = SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "a".repeat(64))).unwrap();
    assert!(!super::sync::is_replaceable_secret(&local));
    assert!(SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "A".repeat(64))).is_err());
}

#[test]
fn lossless_roundtrip_preserves_unknown_fields_and_excludes_macos_local_keys() {
    let raw = serde_json::json!({
        "version": 2,
        "metadata_revision": 4,
        "futureRootFlag": {"nested": [1, 2, 3]},
        "_macosLocalSyncKeys": {"sync.device_seed": "should-stay-in-macos-envelope"},
        "active": {
            "asr": "chan-a",
            "llm": "llm-a",
            "futureActiveField": "keep-active"
        },
        "providers": {
            "futureProvidersField": true,
            "asr": {
                "chan-a": {
                    "providerType": "openai-compatible",
                    "order": 0,
                    "apiKey": "asr-secret-canary",
                    "futureAsrField": "keep-asr",
                    "lastTest": {"ok": true, "at": 10, "extraTestField": 99}
                }
            },
            "llm": {
                "llm-a": {
                    "providerType": "deepseek",
                    "order": 0,
                    "apiKey": "llm-secret-canary",
                    "futureLlmField": "keep-llm"
                }
            }
        },
        "omni": {
            "active": "custom",
            "futureOmniMeta": "keep-omni-meta",
            "providers": {
                "custom": {
                    "apiKey": "omni-secret-canary",
                    "futureOmniEntry": "keep-omni-entry"
                }
            }
        },
        "marketplace": {
            "githubAccessToken": "gho_secret_canary",
            "futureMarketplace": "keep-mkt"
        },
        "extension": {"futureOption": "keep-extension"}
    })
    .to_string();

    let mut root = decode_single_credentials(&raw).unwrap();
    let cleaned = clean_credentials(&root);
    let encoded = serde_json::to_string(&cleaned).unwrap();
    assert!(!encoded.contains(MACOS_LOCAL_SYNC_KEYS_FIELD));
    assert!(!encoded.contains("should-stay-in-macos-envelope"));

    let reparsed: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(reparsed["futureRootFlag"], serde_json::json!({"nested": [1, 2, 3]}));
    assert_eq!(reparsed["active"]["futureActiveField"], "keep-active");
    assert_eq!(reparsed["providers"]["futureProvidersField"], true);
    assert_eq!(reparsed["providers"]["asr"]["chan-a"]["futureAsrField"], "keep-asr");
    assert_eq!(reparsed["providers"]["llm"]["llm-a"]["futureLlmField"], "keep-llm");
    assert_eq!(reparsed["omni"]["futureOmniMeta"], "keep-omni-meta");
    assert_eq!(reparsed["omni"]["providers"]["custom"]["futureOmniEntry"], "keep-omni-entry");
    assert_eq!(reparsed["marketplace"]["futureMarketplace"], "keep-mkt");
    assert_eq!(reparsed["extension"]["futureOption"], "keep-extension");

    // Metadata update preserves unknown fields on surviving entries.
    let mut meta = credential_metadata(&root);
    meta.apply_channel_mutation(
        openless_core::ChannelMutation::Rename {
            kind: ChannelKind::Asr,
            id: "chan-a".into(),
            name: "Renamed".into(),
        },
        |_| false,
    )
    .unwrap();
    apply_credential_metadata(&mut root, meta).unwrap();
    let after_meta: serde_json::Value = serde_json::to_value(&root).unwrap();
    assert_eq!(after_meta["providers"]["asr"]["chan-a"]["futureAsrField"], "keep-asr");

    // Minimal v1 payload with omitted active/providers stays decodable.
    let minimal = decode_single_credentials(r#"{"version":1}"#).unwrap();
    assert_eq!(minimal.version, 1);
    assert!(decode_single_credentials("{}").is_err());
    assert!(decode_single_credentials(r#"{"openless_credentials_storage":"chunked","version":1,"chunks":1}"#).is_err());
}

#[test]
fn retiring_macos_asr_persists_across_credential_serialization_without_losing_other_fields() {
    let retired = crate::build_identity::RETIRED_ASR_PROVIDERS;
    for (providers, expected) in [
        (serde_json::json!({}), ""),
        (
            serde_json::json!({"asr": {
                "local-whisper": {"providerType": "local-whisper", "order": 0},
                "cloud": {"providerType": "openai-compatible", "order": 1}
            }}),
            "cloud",
        ),
    ] {
        let input = serde_json::json!({
            "version": 2,
            "active": {"asr": "local-whisper"},
            "providers": providers,
            "web_search": "synthetic-fixture"
        });
        let mut root = decode_single_credentials(&input.to_string()).unwrap();
        migrate_channels(&mut root);
        let mut metadata = credential_metadata(&root);
        assert!(metadata.retire_asr_providers(retired));
        apply_credential_metadata(&mut root, metadata).unwrap();
        let encoded = serde_json::to_string(&clean_credentials(&root)).unwrap();
        let mut restored = decode_single_credentials(&encoded).unwrap();
        assert_eq!(restored.active.asr, expected);
        assert!(restored.web_search.as_deref() == Some("synthetic-fixture"));
        migrate_channels(&mut restored);
        assert_eq!(restored.active.asr, expected);
        assert!(!credential_metadata(&restored).retire_asr_providers(retired));
    }
}

#[test]
fn invalid_chunk_manifests_are_rejected_without_fallback() {
    for bad in [
        r#"{"openless_credentials_storage":"chunked","version":1,"chunks":0}"#,
        r#"{"openless_credentials_storage":"chunked","version":1,"chunks":99999}"#,
        r#"{"openless_credentials_storage":"chunked","version":2,"chunks":1}"#,
        r#"{"openless_credentials_storage":"chunked","version":1,"generation":"","chunks":1}"#,
        r#"{"openless_credentials_storage":"chunked","version":1,"generation":"../bad","chunks":1}"#,
        r#"{"openless_credentials_storage":"unknown","version":1,"chunks":1}"#,
    ] {
        assert!(classify_storage_head(bad).is_err(), "expected rejection: {bad}");
        let res = load_keyring_credentials_with(
            |account| {
                Ok((account == KEYRING_CREDENTIALS_ACCOUNT).then(|| bad.to_string()))
            },
            |_, _| panic!("must not consolidate corrupt manifest"),
            false,
            |_| {},
        );
        assert!(res.is_err(), "load must reject: {bad}");
    }
}

#[test]
fn credential_payload_chunks_stay_under_windows_blob_limit() {
    let payload = format!(
        "{}{}{}",
        "a".repeat(KEYRING_CHUNK_MAX_UTF16_UNITS + 25),
        "😀".repeat(20),
        "b".repeat(KEYRING_CHUNK_MAX_UTF16_UNITS + 25)
    );
    let chunks = chunk_json_payload(&payload);
    assert!(chunks.len() > 1);
    assert_eq!(chunks.concat(), payload);
    assert!(chunks
        .iter()
        .all(|chunk| chunk.encode_utf16().count() <= KEYRING_CHUNK_MAX_UTF16_UNITS));
}

#[test]
fn macos_legacy_chunk_migration_preserves_old_entries_and_propagates_errors() {
    let mut root = CredsRoot {
        version: 2,
        ..Default::default()
    };
    write_account(
        &mut root,
        CredentialAccount::AsrApiKey,
        Some("fixture-key".repeat(200)),
    );
    let json = serde_json::to_string(&root).unwrap();
    let chunks = chunk_json_payload(&json);
    assert!(chunks.len() > 1);
    let entries = RefCell::new(installed_chunks(&json, Some("legacy-generation")));
    let reads = RefCell::new(Vec::new());
    let writes = RefCell::new(Vec::new());
    let read = |account: &str| {
        reads.borrow_mut().push(account.to_owned());
        Ok(entries.borrow().get(account).cloned())
    };
    let write = |account: &str, value: &str| {
        writes.borrow_mut().push(account.to_owned());
        entries
            .borrow_mut()
            .insert(account.to_owned(), value.to_owned());
        Ok(())
    };

    let loaded = load_keyring_credentials_with(read, write, true, |_| {})
        .unwrap()
        .unwrap();
    assert_eq!(
        lookup_account(&loaded, CredentialAccount::AsrApiKey),
        lookup_account(&root, CredentialAccount::AsrApiKey)
    );
    assert_eq!(*writes.borrow(), [KEYRING_SINGLE_CREDENTIALS_ACCOUNT]);
    assert!(
        read_chunk_manifest(entries.borrow().get(KEYRING_CREDENTIALS_ACCOUNT).unwrap()).is_some(),
        "old v1 manifest stays intact for downgrade/power-loss safety"
    );

    reads.borrow_mut().clear();
    writes.borrow_mut().clear();
    let second = load_keyring_credentials_with(read, write, true, |_| {})
        .unwrap()
        .unwrap();
    assert_eq!(second.version, 2);
    assert_eq!(*reads.borrow(), [KEYRING_SINGLE_CREDENTIALS_ACCOUNT]);
    assert!(writes.borrow().is_empty());

    // Unreadable v2 must never fall back to v1; incomplete v1 chunks must never migrate.
    let mut denied_reads = Vec::new();
    assert!(load_keyring_credentials_with(
        |account| {
            denied_reads.push(account.to_owned());
            Err(anyhow!("fixture access denied"))
        },
        |_, _| panic!("must not overwrite on read failure"),
        true,
        |_| {},
    )
    .is_err());
    assert_eq!(denied_reads, [KEYRING_SINGLE_CREDENTIALS_ACCOUNT]);

    let incomplete_manifest = serde_json::to_string(&CredsChunkManifest {
        openless_credentials_storage: "chunked".into(),
        version: 1,
        generation: None,
        chunks: 2,
    })
    .unwrap();
    assert!(load_keyring_credentials_with(
        |account| match account {
            KEYRING_SINGLE_CREDENTIALS_ACCOUNT => Ok(None),
            KEYRING_CREDENTIALS_ACCOUNT => Ok(Some(incomplete_manifest.clone())),
            "credentials.v1.chunk.0" => Ok(Some("{\"version\":1,".into())),
            _ => Err(anyhow!("fixture chunk denied")),
        },
        |_, _| panic!("must not migrate incomplete payload"),
        true,
        |_| {},
    )
    .is_err());
}

#[test]
fn generation_writer_preserves_old_data_on_precommit_failures_and_head_errors() {
    let old = serde_json::to_string(&root_with_secret(&"old".repeat(1500))).unwrap();
    let new = serde_json::to_string(&root_with_secret(&"new".repeat(1500))).unwrap();
    let initial = installed_chunks(&old, None);
    for failed_piece in 0..chunk_json_payload(&new).len() {
        let values = RefCell::new(initial.clone());
        let writes = Cell::new(0);
        let result = save_chunked_credentials_with(
            &new,
            |key| Ok(values.borrow().get(key).cloned()),
            |key, value| {
                if key != KEYRING_CREDENTIALS_ACCOUNT {
                    let n = writes.get();
                    writes.set(n + 1);
                    if n == failed_piece {
                        anyhow::bail!("fixture failure");
                    }
                }
                values.borrow_mut().insert(key.into(), value.into());
                Ok(())
            },
            |key| {
                values.borrow_mut().remove(key);
                Ok(())
            },
        );
        assert_eq!(
            result.unwrap_err().downcast_ref::<VaultCommitFailure>(),
            Some(&VaultCommitFailure::Unchanged)
        );
        assert_eq!(
            read_chunked_root(&values).providers.asr["stable-channel"].apiKey,
            root_with_secret(&"old".repeat(1500)).providers.asr["stable-channel"].apiKey
        );
        assert_eq!(
            values.borrow().get(KEYRING_CREDENTIALS_ACCOUNT),
            initial.get(KEYRING_CREDENTIALS_ACCOUNT)
        );
    }

    // Verify all head/chunk readback failure modes & lost-ack recovery.
    let old_s = serde_json::to_string(&root_with_secret("old")).unwrap();
    let new_s = serde_json::to_string(&root_with_secret(&"new".repeat(1000))).unwrap();
    for mode in [
        "head_read",
        "chunk_read",
        "corrupt_chunk",
        "head_noop",
        "head_error",
        "head_confirmation",
    ] {
        let values = RefCell::new(installed_chunks(&old_s, Some("old-generation")));
        let switched = Cell::new(false);
        let result = save_chunked_credentials_with(
            &new_s,
            |key| {
                if mode == "head_read" && key == KEYRING_CREDENTIALS_ACCOUNT {
                    anyhow::bail!("fixture");
                }
                if mode == "head_confirmation" && key == KEYRING_CREDENTIALS_ACCOUNT && switched.get()
                {
                    anyhow::bail!("fixture");
                }
                if key.starts_with(KEYRING_CREDENTIALS_CHUNK_PREFIX) && !key.contains("old-generation")
                {
                    if mode == "chunk_read" {
                        anyhow::bail!("fixture");
                    }
                    if mode == "corrupt_chunk" {
                        return Ok(Some("corrupt".into()));
                    }
                }
                Ok(values.borrow().get(key).cloned())
            },
            |key, value| {
                if key == KEYRING_CREDENTIALS_ACCOUNT {
                    if mode == "head_error" {
                        anyhow::bail!("fixture");
                    }
                    if mode == "head_noop" {
                        return Ok(());
                    }
                    switched.set(true);
                }
                values.borrow_mut().insert(key.into(), value.into());
                Ok(())
            },
            |key| {
                values.borrow_mut().remove(key);
                Ok(())
            },
        );
        let err = result.unwrap_err();
        let expected_failure = if mode == "head_confirmation" {
            VaultCommitFailure::Unknown
        } else {
            VaultCommitFailure::Unchanged
        };
        assert_eq!(
            err.downcast_ref::<VaultCommitFailure>(),
            Some(&expected_failure),
            "{mode}"
        );
        let expected_secret = if mode == "head_confirmation" {
            "new".repeat(1000)
        } else {
            "old".into()
        };
        assert_eq!(
            read_chunked_root(&values).providers.asr["stable-channel"]
                .apiKey
                .as_deref(),
            Some(expected_secret.as_str())
        );
    }

    // Lost ack after head commit + cleanup denial still succeeds cleanly.
    for initial in [
        installed_chunks(&old_s, None),
        installed_chunks(&old_s, Some("previous-generation")),
        HashMap::from([(KEYRING_CREDENTIALS_ACCOUNT.into(), old_s.clone())]),
    ] {
        let values = RefCell::new(initial);
        save_chunked_credentials_with(
            &new_s,
            |key| Ok(values.borrow().get(key).cloned()),
            |key, value| {
                values.borrow_mut().insert(key.into(), value.into());
                if key == KEYRING_CREDENTIALS_ACCOUNT {
                    anyhow::bail!("lost native ack");
                }
                Ok(())
            },
            |_| anyhow::bail!("cleanup denied"),
        )
        .unwrap();
        assert_eq!(
            read_chunked_root(&values).providers.asr["stable-channel"]
                .apiKey
                .as_deref(),
            Some("new".repeat(1000).as_str())
        );
    }
}

// =========================================================================
// 4. Secret / PII redaction regressions
// =========================================================================

#[test]
fn debug_formatting_and_error_diagnostics_never_leak_secrets_or_paths() {
    let _guard = lock_global_cache_for_test();
    let canary = "sk_live_private_canary_value_999";
    let mut root = root_with_secret(canary);
    root.web_search = Some(format!(r#"{{"apiKey":"{canary}"}}"#));
    root.deepseek_suite = Some(format!(r#"{{"apiKey":"{canary}"}}"#));
    root.extra.insert("customSecret".into(), serde_json::json!(canary));
    root.providers.llm.insert(
        "llm".into(),
        CredsLlmEntry {
            apiKey: Some(canary.into()),
            extraHeaders: Some(HashMap::from([("x-secret".into(), canary.into())])),
            ..Default::default()
        },
    );
    root.omni.providers.insert(
        "custom".into(),
        CredsOmniEntry {
            apiKey: Some(canary.into()),
            extraHeaders: Some(HashMap::from([("x-omni".into(), canary.into())])),
            ..Default::default()
        },
    );
    write_marketplace_github_token(&mut root, Some(canary.into()));
    let snap = configuration_snapshot_with(true, || Ok(root.clone()))
        .unwrap()
        .credentials;

    assert!(!format!("{root:?}").contains(canary));
    assert!(!format!("{snap:?}").contains(canary));

    // Wrapped serde_json::Error & keyring::Error::BadEncoding must never echo secrets.
    let wrapped_serde = anyhow::Error::new(
        serde_json::from_str::<CredsRoot>(&format!(r#"{{"version":"{canary}"}}"#)).unwrap_err(),
    )
    .context("decode system credential vault payload");
    record_vault_read_failure(&wrapped_serde);
    let recorded = CredentialsVault::last_read_error().unwrap();
    assert_eq!(recorded, "credential payload could not be decoded");
    assert!(!recorded.contains(canary));

    let bad_encoding =
        anyhow::Error::new(keyring::Error::BadEncoding(canary.as_bytes().to_vec()))
            .context(format!("path /Users/alice/{canary}"));
    record_vault_read_failure(&bad_encoding);
    let recorded_bad = CredentialsVault::last_read_error().unwrap();
    assert!(!recorded_bad.contains(canary));
    assert!(!recorded_bad.contains("alice"));

    let cases: Vec<(anyhow::Error, &str)> = vec![
        (
            anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::PermissionDenied, canary))
                .context(canary),
            "io_permission_denied",
        ),
        (
            anyhow::Error::new(serde_json::from_str::<u32>(&format!("\"{canary}\"")).unwrap_err())
                .context(canary),
            "json_data",
        ),
        (
            anyhow::Error::new(serde_json::from_str::<serde_json::Value>("]").unwrap_err()),
            "json_syntax",
        ),
        (
            anyhow::Error::new(serde_json::from_str::<serde_json::Value>("{").unwrap_err()),
            "json_eof",
        ),
        (
            anyhow::Error::new(String::from_utf8(vec![255]).unwrap_err()),
            "invalid_utf8",
        ),
        (
            anyhow::Error::new(keyring::Error::NoStorageAccess(Box::new(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                canary,
            )))),
            "keyring_access_denied",
        ),
        (
            anyhow::Error::new(keyring::Error::BadEncoding(canary.as_bytes().to_vec())),
            "keyring_bad_encoding",
        ),
        (
            anyhow::Error::new(keyring::Error::Invalid(canary.into(), canary.into())),
            "keyring_invalid_attribute",
        ),
        (anyhow::Error::new(keyring::Error::NoEntry), "keyring_no_entry"),
    ];
    for (error, expected) in cases {
        let code = sync_capture_read_error_code(&error);
        assert_eq!(code, expected);
        assert!(!code.contains(canary));
    }

    let hdr_err = parse_extra_headers_json(&format!(r#"{{"bad header {canary}":"v"}}"#))
        .unwrap_err()
        .to_string();
    assert!(!hdr_err.contains(canary));
    let rt_err = parse_omni_realtime_options(&format!(r#"{{"mistakenSecret":"{canary}"}}"#))
        .unwrap_err()
        .to_string();
    assert!(!rt_err.contains(canary));
    reset_credentials_cache_for_tests();
}

// =========================================================================
// 5. Channel migration, accounts, Omni & Encrypted Sync regressions
// =========================================================================

#[test]
fn restored_volcengine_api_key_stays_bound_to_the_enabled_channel() {
    let mut root = root_with_secret("inactive");
    root.providers
        .asr
        .get_mut("stable-channel")
        .unwrap()
        .channel
        .enabled = false;
    root.providers.asr.insert(
        "foundry-local-whisper".into(),
        CredsAsrEntry {
            channel: ChannelMeta {
                providerType: Some("volcengine".into()),
                order: Some(2),
                ..Default::default()
            },
            authMode: Some("api_key".into()),
            volcengineApiKey: Some("configured".into()),
            model: Some("bigasr".into()),
            ..Default::default()
        },
    );
    for enabled in [true, false] {
        root.providers
            .asr
            .get_mut("foundry-local-whisper")
            .unwrap()
            .channel
            .enabled = enabled;
        let snapshot = configuration_snapshot_with(false, || Ok(root.clone())).unwrap();
        assert_eq!(
            snapshot.active_asr_provider,
            if enabled { "volcengine" } else { "" }
        );
        assert_eq!(
            snapshot.credentials.asr_model.as_deref(),
            enabled.then_some("bigasr")
        );
        assert_eq!(snapshot.credentials.volcengine_api_key.is_some(), enabled);
        assert!(snapshot.credentials.asr_api_key.is_none());
        assert_eq!(root.active.asr, "stable-channel");
    }
}

#[test]
fn channel_migration_and_metadata_cas_preserve_identities_and_secrets() {
    let mut root = CredsRoot::default();
    root.active.asr = "missing".into();
    root.providers.asr.insert(
        "aaa-empty".into(),
        CredsAsrEntry::default(),
    );
    root.providers.asr.insert(
        "volcengine".into(),
        CredsAsrEntry {
            appKey: Some("vk".into()),
            accessKey: Some("ak".into()),
            ..Default::default()
        },
    );
    assert!(migrate_channels(&mut root));
    assert_eq!(root.active.asr, "volcengine");
    assert_eq!(
        channel_provider_type("volcengine", &root.providers.asr["volcengine"]),
        "volcengine"
    );
    assert!(!migrate_channels(&mut root), "migration must be idempotent");

    let snap = configuration_snapshot_with(false, || Ok(root.clone())).unwrap();
    assert_eq!(snap.active_asr_provider, "volcengine");
    assert_eq!(snap.credentials.volcengine_app_key.as_deref(), Some("vk"));
    assert!(configuration_snapshot_with(false, || Err(anyhow!("locked"))).is_err());

    let stale = openless_core::CredentialMetadata::from_parts(
        Vec::new(),
        Vec::new(),
        "",
        "",
        "custom",
        root.metadata_revision,
    );
    assert!(apply_credential_metadata(&mut root, stale).is_err());

    // Blank newly created channel with providerType survives clean_credentials.
    root.providers.asr.insert(
        "new-chan".into(),
        CredsAsrEntry {
            channel: ChannelMeta {
                providerType: Some("groq".into()),
                order: Some(2),
                enabled: true,
                lastTest: None,
            },
            ..Default::default()
        },
    );
    assert!(clean_credentials(&root).providers.asr.contains_key("new-chan"));
}

#[test]
fn llm_headers_temperature_and_omni_realtime_options_are_scoped_and_validated() {
    for name in ["Authorization", "content-type", "ACCEPT", "Host", "Content-Length"] {
        let err = parse_extra_headers_json(&format!(r#"{{"{name}":"secret"}}"#))
            .unwrap_err()
            .to_string();
        assert!(err.contains("reserved extra header name"));
    }
    assert_eq!(parse_llm_temperature("").unwrap(), None);
    assert_eq!(parse_llm_temperature(" 0.35 ").unwrap(), Some(0.35));
    for bad in ["abc", "-0.1", "2.1", "NaN", "inf"] {
        assert!(parse_llm_temperature(bad).is_err());
    }

    let mut root = CredsRoot::default();
    root.active.llm = "channel-a".into();
    set_llm_temperature_for_provider_in_root(&mut root, "channel-b", Some(0.35));
    set_llm_extra_headers_for_provider_in_root(
        &mut root,
        "channel-b",
        HashMap::from([("x-z".into(), "2".into()), ("x-a".into(), "1".into())]),
    );
    assert_eq!(llm_temperature_string(&root, "channel-b").as_deref(), Some("0.35"));
    assert_eq!(
        llm_extra_headers_json(&root, "channel-b").unwrap().as_deref(),
        Some(r#"{"x-a":"1","x-z":"2"}"#)
    );
    assert_eq!(llm_extra_headers_json(&root, "channel-a").unwrap(), None);

    // Omni realtime options + headers + legacy empty "" omni slot recovery.
    root.omni = CredsOmni::default();
    root.omni.active = String::new();
    root.omni.providers.insert(
        String::new(),
        CredsOmniEntry {
            apiKey: Some("legacy-omni-key".into()),
            ..Default::default()
        },
    );
    assert!(migrate_channels(&mut root));
    assert_eq!(root.omni.active, "custom");
    assert_eq!(
        lookup_omni_account(&root, "custom", CredentialAccount::OmniApiKey)
            .unwrap()
            .as_deref(),
        Some("legacy-omni-key")
    );

    write_omni_account(
        &mut root,
        "openai-realtime",
        CredentialAccount::OmniModel,
        Some("gpt-realtime".into()),
    )
    .unwrap();
    let opts = parse_omni_realtime_options(
        r#"{"authMode":"headers","reasoningEffort":"none","reasoningFallback":false}"#,
    )
    .unwrap();
    set_omni_realtime_options_in_root(&mut root, "openai-realtime", opts);
    assert!(omni_realtime_options_json(&root, "openai-realtime")
        .unwrap()
        .is_some());
    let rt_headers = parse_omni_extra_headers_for_provider(
        &root,
        "openai-realtime",
        r#"{"Authorization":"Bearer custom","x-tenant":"one"}"#,
    )
    .unwrap();
    assert_eq!(
        rt_headers.get("authorization").map(String::as_str),
        Some("Bearer custom")
    );
    assert!(parse_omni_extra_headers_for_type("custom", r#"{"Authorization":"x"}"#).is_err());
    root.omni
        .providers
        .get_mut("openai-realtime")
        .unwrap()
        .extraHeaders = Some(rt_headers);
    assert!(!omni_extra_headers(&root, "openai-realtime").is_empty());
    assert_eq!(omni_temperature_string(&root, "openai-realtime"), None);
    assert!(omni_extra_headers_json(&root, "openai-realtime")
        .unwrap()
        .is_some());
}

#[test]
fn sync_gate_lease_capture_restore_and_readonly_legacy_recovery() {
    let temp = Temporary::new();
    let path = temp.0.join("generation.json");
    let gate = SyncWriteGate::open(path.clone()).unwrap();

    let mut installed = None;
    install_sync_write_gate(&mut installed, gate.clone()).unwrap();
    install_sync_write_gate(&mut installed, gate.clone()).unwrap();
    let other = SyncWriteGate::open(temp.0.join("other.json")).unwrap();
    assert!(install_sync_write_gate(&mut installed, other).is_err());

    mutate_credentials_with(
        Some(gate.clone()),
        ChangeOrigin::User,
        || {
            assert!(gate.try_exclusive().is_err());
            Ok(root_with_secret("old"))
        },
        |root| {
            root.active.asr = "changed".into();
            Ok(true)
        },
        |_| {
            assert!(gate.try_exclusive().is_err());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 1);

    // Pre-commit Unchanged aborts permit cleanly; Unknown leaves recovery_required.
    assert!(mutate_credentials_with(
        Some(gate.clone()),
        ChangeOrigin::User,
        || Ok(root_with_secret("old")),
        |_| Ok(true),
        |_| Err(VaultCommitFailure::Unchanged.into()),
    )
    .is_err());
    assert!(!gate.recovery_required().unwrap());

    assert!(mutate_credentials_with(
        Some(gate.clone()),
        ChangeOrigin::User,
        || Ok(root_with_secret("old")),
        |_| Ok(true),
        |_| Err(VaultCommitFailure::Unknown.into()),
    )
    .is_err());
    assert!(gate.recovery_required().unwrap());

    // Capture & restore preserves local OAuth, web_search, deepseek_suite, and unknown fields.
    let mut root = root_with_secret("asr-secret");
    root.marketplace.githubAccessToken = Some(MarketplaceGithubToken("local-oauth".into()));
    root.web_search = Some(r#"{"provider":"tavily"}"#.into());
    root.extra.insert("localUnknown".into(), serde_json::json!(42));
    root.providers
        .asr
        .get_mut("stable-channel")
        .unwrap()
        .channel
        .lastTest = Some(ChannelTest {
        ok: true,
        latencyMs: Some(5),
        at: 1,
        error: None,
        extra: Default::default(),
    });
    let captured = capture_sync_credentials_with(|| Ok(root.clone())).unwrap();
    assert!(!format!("{captured:?}").contains("asr-secret"));
    assert!(!captured
        .credentials
        .iter()
        .any(|r| r.accounts.values().any(|v| v == "local-oauth")));
    let restored = apply_sync_credentials_root(&root, &captured).unwrap();
    assert_eq!(export_sync_credentials_root(&restored).unwrap(), captured);
    assert_eq!(
        lookup_marketplace_github_token(&restored).as_deref(),
        Some("local-oauth")
    );
    assert_eq!(restored.web_search.as_deref(), Some(r#"{"provider":"tavily"}"#));
    assert_eq!(restored.extra.get("localUnknown"), Some(&serde_json::json!(42)));

    // Bound cold reads use the vault, independent of any previous plaintext file.
    let legacy_file = temp.0.join("legacy.json");
    let raw_legacy = serde_json::to_vec(&root).unwrap();
    std::fs::write(&legacy_file, &raw_legacy).unwrap();
    let loaded = load_credentials_for_sync_binding_with(
        true,
        || {
            load_desktop_credentials_readonly_with(
                |key| Ok((key == KEYRING_SINGLE_CREDENTIALS_ACCOUNT)
                    .then(|| String::from_utf8(raw_legacy.clone()).unwrap())),
                true,
            )
        },
        || panic!("bound read must stay read-only"),
    )
    .unwrap().expect("stored account");
    assert_eq!(
        loaded.providers.asr["stable-channel"].apiKey.as_deref(),
        Some("asr-secret")
    );
    assert_eq!(std::fs::read(&legacy_file).unwrap(), raw_legacy);

    let pre_json = load_desktop_credentials_readonly_with(
        |account| Ok((account == "omni.api_key").then(|| "legacy-omni-secret".into())),
        true,
    )
    .unwrap().expect("legacy account");
    assert_eq!(
        pre_json.omni.providers["custom"].apiKey.as_deref(),
        Some("legacy-omni-secret")
    );
}

#[test]
fn llm_context_window_is_scoped_lossless_syncable_and_keeps_blank_draft_deletable() {
    let _guard = lock_global_cache_for_test();
    let context_account = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    assert_eq!(context_account, "ark.polish_context_window_minutes");
    assert!(!openless_core::llm_protocol::CONFIG_ACCOUNTS.contains(&context_account));

    // Legacy payloads omit the field cleanly and keep unknown attributes lossless.
    let legacy = serde_json::json!({
        "version": 2,
        "active": { "asr": "asr-a", "llm": "channel-a" },
        "providers": {
            "asr": {},
            "llm": {
                "channel-a": {
                    "providerType": "gemini",
                    "order": 0,
                    "apiKey": "canary-llm-key",
                    "lastTest": { "ok": true, "at": 42 },
                    "futureLlmField": "keep-me"
                },
                "channel-b": {
                    "providerType": "openai",
                    "order": 1
                }
            }
        }
    })
    .to_string();
    let mut root = decode_single_credentials(&legacy).unwrap();
    assert!(llm_context_window(&root, "channel-a").is_none());
    let encoded_legacy = serde_json::to_value(&root).unwrap();
    assert!(encoded_legacy["providers"]["llm"]["channel-a"]
        .get("polishContextWindowMinutes")
        .is_none());
    assert_eq!(
        encoded_legacy["providers"]["llm"]["channel-a"]["futureLlmField"],
        "keep-me"
    );

    // Removing when already unset or targeting a missing channel is a no-op.
    assert!(!set_llm_context_window_for_provider_in_root(
        &mut root, "missing", None
    ));
    assert!(!root.providers.llm.contains_key("missing"));
    assert!(!set_llm_context_window_for_provider_in_root(
        &mut root,
        "channel-a",
        None
    ));

    // Setting applies strictly per channel (including non-selectable providers like gemini)
    // and preserves lastTest and unknown fields.
    assert!(set_llm_context_window_for_provider_in_root(
        &mut root,
        "channel-a",
        Some(0)
    ));
    assert!(!set_llm_context_window_for_provider_in_root(
        &mut root,
        "channel-a",
        Some(0)
    ));
    assert_eq!(llm_context_window(&root, "channel-a").as_deref(), Some("0"));
    assert_eq!(llm_context_window(&root, "channel-b"), None);
    assert!(root.providers.llm["channel-a"].channel.lastTest.is_some());
    assert!(!format!("{root:?}").contains("canary-llm-key"));

    assert!(set_llm_context_window_for_provider_in_root(
        &mut root,
        "channel-a",
        Some(60)
    ));
    assert_eq!(
        llm_context_window(&root, "channel-a").as_deref(),
        Some("60")
    );

    // Warm-cache SystemCredentialStore reads work for non-selectable providers and reject wrong namespace.
    store_credentials_cache(&root);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = crate::credential_store::SystemCredentialStore::new(
            None,
            std::sync::Arc::new(openless_core::TokioTaskSpawner),
        );
        let key_a = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("channel-a".into()),
            context_account,
        )
        .unwrap();
        let key_b = CredentialKey::new(
            CredentialNamespace::Llm,
            Some("channel-b".into()),
            context_account,
        )
        .unwrap();
        assert_eq!(
            store.read(key_a).await.unwrap().unwrap().expose_secret(),
            "60"
        );
        assert!(store.read(key_b).await.unwrap().is_none());
        let wrong_ns = CredentialKey::new(
            CredentialNamespace::Asr,
            Some("channel-a".into()),
            context_account,
        )
        .unwrap();
        assert_eq!(
            store.read(wrong_ns).await.unwrap_err().code,
            BackendErrorCode::InvalidArgument
        );
    });
    reset_credentials_cache_for_tests();

    // Sync export/import round-trips non-selectable channel limits, omits unset channels,
    // normalizes empty strings to None, and rejects out-of-range values.
    let captured = export_sync_credentials_root(&root).unwrap();
    let rec_a = captured
        .credentials
        .iter()
        .find(|r| {
            r.namespace == openless_core::credentials::SyncNamespace::Llm
                && r.channel_id == "channel-a"
        })
        .unwrap();
    let rec_b = captured
        .credentials
        .iter()
        .find(|r| {
            r.namespace == openless_core::credentials::SyncNamespace::Llm
                && r.channel_id == "channel-b"
        })
        .unwrap();
    assert_eq!(
        rec_a.accounts.get(context_account).map(String::as_str),
        Some("60")
    );
    assert!(!rec_b.accounts.contains_key(context_account));

    let restored = apply_sync_credentials_root(&root, &captured).unwrap();
    assert_eq!(
        llm_context_window(&restored, "channel-a").as_deref(),
        Some("60")
    );
    assert_eq!(llm_context_window(&restored, "channel-b"), None);

    let mut cleared_snapshot = captured.clone();
    cleared_snapshot
        .credentials
        .iter_mut()
        .find(|r| {
            r.namespace == openless_core::credentials::SyncNamespace::Llm
                && r.channel_id == "channel-a"
        })
        .unwrap()
        .accounts
        .insert(context_account.into(), String::new());
    let cleared = apply_sync_credentials_root(&root, &cleared_snapshot).unwrap();
    assert!(cleared.providers.llm["channel-a"]
        .polishContextWindowMinutes
        .is_none());
    assert!(
        serde_json::to_value(&cleared).unwrap()["providers"]["llm"]["channel-a"]
            .get("polishContextWindowMinutes")
            .is_none()
    );

    let mut invalid_snapshot = captured.clone();
    invalid_snapshot
        .credentials
        .iter_mut()
        .find(|r| {
            r.namespace == openless_core::credentials::SyncNamespace::Llm
                && r.channel_id == "channel-a"
        })
        .unwrap()
        .accounts
        .insert(context_account.into(), "61".into());
    assert!(apply_sync_credentials_root(&root, &invalid_snapshot).is_err());

    // Empty / whitespace legacy value is omitted from sync export.
    let mut empty_value_root = root.clone();
    empty_value_root
        .providers
        .llm
        .get_mut("channel-a")
        .unwrap()
        .polishContextWindowMinutes = Some("   ".into());
    let empty_export = export_sync_credentials_root(&empty_value_root).unwrap();
    let empty_rec_a = empty_export
        .credentials
        .iter()
        .find(|r| {
            r.namespace == openless_core::credentials::SyncNamespace::Llm
                && r.channel_id == "channel-a"
        })
        .unwrap();
    assert!(!empty_rec_a.accounts.contains_key(context_account));

    // Clearing back to inherit omits the field from JSON.
    assert!(set_llm_context_window_for_provider_in_root(
        &mut root,
        "channel-a",
        None
    ));
    let encoded_cleared = serde_json::to_value(&root).unwrap();
    assert!(encoded_cleared["providers"]["llm"]["channel-a"]
        .get("polishContextWindowMinutes")
        .is_none());
    assert_eq!(
        encoded_cleared["providers"]["llm"]["channel-a"]["futureLlmField"],
        "keep-me"
    );

    // Draft containing only polishContextWindowMinutes stays blank/deletable,
    // while clean_credentials retains a non-typed entry that carries a non-empty limit.
    let mut draft_root = CredsRoot::default();
    draft_root.providers.llm.insert(
        "draft-chan".into(),
        CredsLlmEntry {
            channel: ChannelMeta {
                providerType: Some("openai".into()),
                ..Default::default()
            },
            polishContextWindowMinutes: Some("5".into()),
            ..Default::default()
        },
    );
    assert!(!channel_has_secrets(
        &draft_root,
        ChannelKind::Llm,
        "draft-chan"
    ));
    draft_root.providers.llm.insert(
        "draft-zero".into(),
        CredsLlmEntry {
            channel: ChannelMeta {
                providerType: Some("openai".into()),
                ..Default::default()
            },
            polishContextWindowMinutes: Some("0".into()),
            ..Default::default()
        },
    );
    assert!(!channel_has_secrets(
        &draft_root,
        ChannelKind::Llm,
        "draft-zero"
    ));

    let mut untyped_root = CredsRoot::default();
    untyped_root.providers.llm.insert(
        "keep-limit".into(),
        CredsLlmEntry {
            polishContextWindowMinutes: Some("10".into()),
            ..Default::default()
        },
    );
    untyped_root.providers.llm.insert(
        "drop-empty".into(),
        CredsLlmEntry {
            polishContextWindowMinutes: Some("   ".into()),
            ..Default::default()
        },
    );
    let cleaned = clean_credentials(&untyped_root);
    assert!(cleaned.providers.llm.contains_key("keep-limit"));
    assert!(!cleaned.providers.llm.contains_key("drop-empty"));
}
