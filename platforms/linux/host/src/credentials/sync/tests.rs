use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use openless_core::credentials::SyncWriteGate;
use openless_core::credentials::{
    ChannelKind, ChannelMutation, ChannelMutationResult, CredentialKey, CredentialNamespace,
    CredentialStore, ProviderSlot, SecretValue, SyncChannel, SyncCredentialRecord, SyncCredentials,
    SyncNamespace,
};
use openless_core::{BackendError, BackendErrorCode};

use super::super::transactions::{Wallet, WalletKey};
use super::super::{
    LinuxCredentialStore, ASR_API_KEY_ACCOUNT, ASR_ENDPOINT_ACCOUNT, OMNI_API_KEY_ACCOUNT,
};
use super::with_export_guard;

#[derive(Default)]
struct MemoryWallet {
    entries: RefCell<HashMap<String, SecretValue>>,
}

impl Wallet for MemoryWallet {
    fn read_key(&self, key: WalletKey<'_>) -> Result<Option<SecretValue>, BackendError> {
        Ok(self.entries.borrow().get(&key.account()?).cloned())
    }

    fn write_key(
        &self,
        key: WalletKey<'_>,
        value: Option<&SecretValue>,
    ) -> Result<(), BackendError> {
        let account = key.account()?;
        match value {
            Some(secret) => {
                self.entries.borrow_mut().insert(account, secret.clone());
            }
            None => {
                self.entries.borrow_mut().remove(&account);
            }
        }
        Ok(())
    }
}

fn open_gate(dir: &std::path::Path, name: &str) -> Arc<SyncWriteGate> {
    openless_adapters_storage::filesystem::install();
    SyncWriteGate::open(dir.join(name)).unwrap()
}

fn empty_snapshot() -> SyncCredentials {
    SyncCredentials {
        channels: Vec::new(),
        credentials: Vec::new(),
    }
}

fn omni_snapshot(id: &str, secret: &str) -> SyncCredentials {
    SyncCredentials {
        channels: vec![SyncChannel {
            id: id.into(),
            namespace: SyncNamespace::Omni,
            provider_type: id.into(),
            name: id.into(),
            enabled: true,
            order: 0,
            active: true,
            configuration: Default::default(),
        }],
        credentials: vec![SyncCredentialRecord {
            channel_id: id.into(),
            namespace: SyncNamespace::Omni,
            accounts: [(OMNI_API_KEY_ACCOUNT.into(), secret.into())].into(),
        }],
    }
}

fn create_channel(store: &LinuxCredentialStore, kind: ChannelKind, name: &str) -> String {
    let ChannelMutationResult::Created(id) = store
        .mutate_channel_with(
            ChannelMutation::Create {
                kind,
                provider_type: "openai-compatible".into(),
                name: name.into(),
            },
            |_| panic!("creation must not remove secrets"),
        )
        .unwrap()
    else {
        panic!("expected Created")
    };
    id
}

#[tokio::test]
async fn bind_sync_gate_is_idempotent_and_rejects_mismatched_gates_and_permits() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate_a = open_gate(root.path(), "gate-a/generation.json");
    let gate_b = open_gate(root.path(), "gate-b/generation.json");

    let permit_b = gate_b.try_exclusive().unwrap();
    assert_eq!(
        store
            .export_sync_credentials(&permit_b)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        store
            .replace_sync_credentials(empty_snapshot(), &permit_b)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );

    store.bind_sync_gate(Arc::clone(&gate_a)).unwrap();
    store.bind_sync_gate(Arc::clone(&gate_a)).unwrap();
    assert_eq!(
        store.bind_sync_gate(Arc::clone(&gate_b)).unwrap_err().code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        store
            .export_sync_credentials(&permit_b)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        store
            .replace_sync_credentials(empty_snapshot(), &permit_b)
            .await
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(
        store
            .restore_with_permit(empty_snapshot(), &MemoryWallet::default(), None)
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
}

#[test]
fn channel_and_active_provider_mutations_track_generation_and_respect_exclusive_permit() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    assert_eq!(gate.generation().unwrap().get(), 0);

    let first = create_channel(&store, ChannelKind::Asr, "First");
    assert_eq!(gate.generation().unwrap().get(), 1);
    let second = create_channel(&store, ChannelKind::Asr, "Second");
    assert_eq!(gate.generation().unwrap().get(), 2);

    // Repeating the same trimmed name skips disk write and keeps generation intact.
    let before_bytes = std::fs::read(&store.metadata_path).unwrap();
    store
        .mutate_channel_with(
            ChannelMutation::Rename {
                kind: ChannelKind::Asr,
                id: first.clone(),
                name: "  First  ".into(),
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 2);
    assert_eq!(std::fs::read(&store.metadata_path).unwrap(), before_bytes);

    store
        .mutate_channel_with(
            ChannelMutation::Rename {
                kind: ChannelKind::Asr,
                id: first.clone(),
                name: "Renamed".into(),
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 3);

    store
        .mutate_channel_with(
            ChannelMutation::Reorder {
                kind: ChannelKind::Asr,
                ids: vec![second.clone(), first.clone()],
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 4);

    store
        .mutate_channel_with(
            ChannelMutation::Reorder {
                kind: ChannelKind::Asr,
                ids: vec![second.clone(), first.clone()],
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 4);

    store
        .mutate_channel_with(
            ChannelMutation::SetProviderType {
                kind: ChannelKind::Asr,
                id: second.clone(),
                provider_type: "volcengine".into(),
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 5);

    // Recording and clearing connection tests updates local metadata without bumping sync generation.
    store
        .mutate_channel_with(
            ChannelMutation::RecordTest {
                kind: ChannelKind::Asr,
                id: second.clone(),
                ok: true,
                latency_ms: Some(42),
                at: 100,
                error: None,
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 5);
    assert!(LinuxCredentialStore::open(root.path())
        .unwrap()
        .snapshot()
        .unwrap()
        .metadata
        .list_channels(ChannelKind::Asr)
        .iter()
        .any(|c| c.id == second && c.last_test.is_some()));

    store
        .mutate_channel_with(
            ChannelMutation::InvalidateTest {
                kind: ChannelKind::Asr,
                id: second.clone(),
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 5);

    store
        .set_active_provider_immediate(ProviderSlot::Asr, &first)
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 6);
    store
        .set_active_provider_immediate(ProviderSlot::Asr, &first)
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 6);

    // Non-blank DeleteIfBlank is a no-op with no write and no generation bump.
    let before_blank = std::fs::read(&store.metadata_path).unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Asr,
                    id: first.clone(),
                },
                |_| panic!("must not remove keys")
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );
    assert_eq!(gate.generation().unwrap().get(), 6);
    assert_eq!(std::fs::read(&store.metadata_path).unwrap(), before_blank);

    store
        .mutate_channel_with(
            ChannelMutation::SetEnabled {
                kind: ChannelKind::Asr,
                id: first.clone(),
                enabled: false,
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 7);
    assert_eq!(
        store
            .set_active_provider_immediate(ProviderSlot::Asr, &first)
            .unwrap_err()
            .code,
        BackendErrorCode::InvalidState
    );
    assert_eq!(gate.generation().unwrap().get(), 7);
    assert!(!gate.recovery_required().unwrap());

    // Active exclusive restore blocks channel/provider/credential mutations and readonly export.
    let permit = gate.try_exclusive().unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::Rename {
                    kind: ChannelKind::Asr,
                    id: first.clone(),
                    name: "Blocked".into(),
                },
                |_| Ok(()),
            )
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        store
            .set_active_provider_immediate(ProviderSlot::Asr, &second)
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        store
            .store_key_with(
                CredentialKey::new(
                    CredentialNamespace::Asr,
                    Some(second.clone()),
                    ASR_API_KEY_ACCOUNT
                )
                .unwrap(),
                Some(SecretValue::new("sk-blocked")),
                |_, _| panic!("must not touch wallet while restore holds exclusive permit"),
            )
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        with_export_guard(&store.sync_gate, || Ok(()))
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    // Non-synced Marketplace keys remain writable during exclusive restore.
    store
        .store_key_with(
            CredentialKey::new(CredentialNamespace::Marketplace, None, "token").unwrap(),
            Some(SecretValue::new("gho_fixture")),
            |_, _| Ok(()),
        )
        .unwrap();
    drop(permit);

    store
        .mutate_channel_with(
            ChannelMutation::Delete {
                kind: ChannelKind::Asr,
                id: first,
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 8);
    assert!(!gate.recovery_required().unwrap());
}

#[test]
fn credential_writes_abort_on_known_error_fence_on_unknown_and_allow_local_read_verification() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    store
        .set_active_provider_immediate(ProviderSlot::Omni, "bailian")
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 1);

    // Unscoped Omni resolves to the active Omni channel and bumps generation.
    let omni_unscoped =
        CredentialKey::new(CredentialNamespace::Omni, None, OMNI_API_KEY_ACCOUNT).unwrap();
    let wallet = MemoryWallet::default();
    store
        .store_key_with(
            omni_unscoped.clone(),
            Some(SecretValue::new("omni-secret")),
            |key, val| {
                assert_eq!(key.key.provider_id.as_deref(), Some("bailian"));
                wallet.write_key(key, val)
            },
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 2);

    // Guaranteed-unchanged failure aborts permit cleanly without fencing sync.
    let err = store
        .store_key_with(
            CredentialKey::new(
                CredentialNamespace::Asr,
                Some("ch".into()),
                ASR_API_KEY_ACCOUNT,
            )
            .unwrap(),
            Some(SecretValue::new("sk-fail")),
            |_, _| {
                Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "locked test wallet",
                ))
            },
        )
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert_eq!(gate.generation().unwrap().get(), 2);
    assert!(!gate.recovery_required().unwrap());

    // OutcomeUnknown leaves pending intent and fences SyncWriteGate.
    let asr_key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some("ch".into()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    let err = store
        .store_key_with(
            asr_key.clone(),
            Some(SecretValue::new("sk-uncertain")),
            |_, _| Err(super::super::transactions::unknown()),
        )
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::OutcomeUnknown);
    assert!(gate.recovery_required().unwrap());
    assert_eq!(
        with_export_guard(&store.sync_gate, || {
            store.export_sync_credentials_with(&wallet)
        })
        .unwrap_err()
        .code,
        BackendErrorCode::OutcomeUnknown
    );

    // Explicit read confirms Linux's local metadata without prematurely clearing the sync fence.
    let verified = store
        .read_with(asr_key.clone(), |_| {
            Ok(Some(SecretValue::new("sk-uncertain")))
        })
        .unwrap()
        .unwrap();
    assert_eq!(verified.expose_secret(), "sk-uncertain");
    assert!(store.snapshot().unwrap().uncertain_keys.is_empty());
    assert!(store.snapshot().unwrap().keys.contains(&asr_key));
    assert!(gate.recovery_required().unwrap());

    // Marketplace writes remain unaffected even when sync is recovery-fenced.
    store
        .store_key_with(
            CredentialKey::new(CredentialNamespace::Marketplace, None, "token").unwrap(),
            Some(SecretValue::new("gho_fixture")),
            |key, val| wallet.write_key(key, val),
        )
        .unwrap();
    // Normal readers must still fail closed. Only a recovery lease can
    // inspect the revision until the interrupted credential write is reconciled.
    assert_eq!(
        gate.generation(),
        Err(openless_core::local_documents::DocumentError::RecoveryRequired)
    );
    let recovery = gate.try_exclusive_recovery().unwrap();
    assert_eq!(recovery.generation().unwrap().get(), 2);
    drop(recovery);
    assert!(gate.recovery_required().unwrap());
}

#[test]
fn partial_channel_deletion_commits_confirmed_key_removal_and_stays_retryable() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let id = create_channel(&store, ChannelKind::Asr, "Cloud");
    let first_key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    let second_key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_ENDPOINT_ACCOUNT,
    )
    .unwrap();
    store
        .update_metadata(|state| {
            state.keys = vec![first_key.clone(), second_key.clone()];
            Ok(())
        })
        .unwrap();
    let gen_before = gate.generation().unwrap();

    let err = store
        .mutate_channel_with(
            ChannelMutation::Delete {
                kind: ChannelKind::Asr,
                id: id.clone(),
            },
            |key| {
                if key.key == &second_key {
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "locked test wallet",
                    ));
                }
                Ok(())
            },
        )
        .unwrap_err();
    assert_eq!(err.code, BackendErrorCode::Persistence);
    assert!(!gate.recovery_required().unwrap());
    assert!(gate.generation().unwrap() > gen_before);
    let after_partial = gate.generation().unwrap();
    assert!(!store.snapshot().unwrap().keys.contains(&first_key));
    assert!(store.snapshot().unwrap().keys.contains(&second_key));

    store
        .mutate_channel_with(
            ChannelMutation::Delete {
                kind: ChannelKind::Asr,
                id,
            },
            |_| Ok(()),
        )
        .unwrap();
    assert!(gate.generation().unwrap() > after_partial);
    assert!(store.snapshot().unwrap().keys.is_empty());
}

#[test]
fn export_guard_rejects_inflight_mutation_and_late_gate_binding() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");

    // Late gate binding during an unbound export must fail closed with Busy.
    assert_eq!(
        with_export_guard(&store.sync_gate, || {
            store.bind_sync_gate(Arc::clone(&gate))?;
            Ok(())
        })
        .unwrap_err()
        .code,
        BackendErrorCode::Busy
    );

    // An overlapping mutation permit invalidates coherent_generation observation.
    let permit = gate.begin_mutation().unwrap();
    assert_eq!(
        with_export_guard(&store.sync_gate, || Ok(()))
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    permit.abort_unmodified().unwrap();
    assert!(with_export_guard(&store.sync_gate, || Ok(())).is_ok());

    // A mutation that starts while export is in flight invalidates the closing check.
    assert_eq!(
        with_export_guard(&store.sync_gate, || {
            let overlapping = gate.begin_mutation().unwrap();
            overlapping
                .commit(openless_core::credentials::ChangeOrigin::User)
                .unwrap();
            Ok(())
        })
        .unwrap_err()
        .code,
        BackendErrorCode::Busy
    );
}

#[test]
fn bound_restore_preserves_non_synced_keys_and_slow_wallet_update_does_not_deadlock() {
    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let wallet = MemoryWallet::default();

    let market_key = CredentialKey::new(
        CredentialNamespace::Marketplace,
        None,
        openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
    )
    .unwrap();
    assert_eq!(market_key.account, "github.oauth_token");
    let raw_omni =
        CredentialKey::new(CredentialNamespace::Omni, None, OMNI_API_KEY_ACCOUNT).unwrap();
    store
        .store_key_with(
            market_key.clone(),
            Some(SecretValue::new("gho_test")),
            |k, v| wallet.write_key(k, v),
        )
        .unwrap();
    store
        .store_key_with(
            raw_omni.clone(),
            Some(SecretValue::new("legacy-omni")),
            |k, v| wallet.write_key(k, v),
        )
        .unwrap();

    let gen_before_restore = gate.generation().unwrap();
    let permit = gate.try_exclusive().unwrap();
    store
        .restore_with_permit(omni_snapshot("bailian", "restored"), &wallet, Some(&permit))
        .unwrap();
    // Generation bump belongs to ExclusivePermit::finish_restore in CoreSyncStore.
    assert_eq!(gate.generation().unwrap(), gen_before_restore);
    let exported = store.export_sync_credentials_with(&wallet).unwrap();
    assert_eq!(exported.channels.len(), 1);
    assert_eq!(
        exported.credentials[0]
            .accounts
            .get(OMNI_API_KEY_ACCOUNT)
            .map(String::as_str),
        Some("restored")
    );
    assert_eq!(
        store
            .read_with(market_key, |k| wallet.read_key(k))
            .unwrap()
            .unwrap()
            .expose_secret(),
        "gho_test"
    );
    assert!(store.snapshot().unwrap().keys.contains(&raw_omni));
    drop(permit);

    // Concurrent active-provider update during a slow wallet write must not deadlock.
    store
        .store_key_with(
            CredentialKey::new(CredentialNamespace::Omni, None, OMNI_API_KEY_ACCOUNT).unwrap(),
            Some(SecretValue::new("pinned")),
            |selected, value| {
                assert_eq!(selected.key.provider_id.as_deref(), Some("bailian"));
                store.set_active_provider_immediate(ProviderSlot::Omni, "second")?;
                wallet.write_key(selected, value)
            },
        )
        .unwrap();
    assert!(!gate.recovery_required().unwrap());
    assert_eq!(
        store
            .snapshot()
            .unwrap()
            .metadata
            .active_provider(ProviderSlot::Omni),
        "second"
    );
    assert_eq!(
        store
            .read_with(
                CredentialKey::new(
                    CredentialNamespace::Omni,
                    Some("bailian".into()),
                    OMNI_API_KEY_ACCOUNT,
                )
                .unwrap(),
                |k| wallet.read_key(k),
            )
            .unwrap()
            .unwrap()
            .expose_secret(),
        "pinned"
    );
}

#[test]
fn legacy_import_tracks_sync_generation_and_recovers_from_partial_wallet_failure() {
    use openless_core::credentials_legacy::decode_legacy_credentials;
    const LEGACY: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/core/tests/fixtures/credentials-legacy-v2.json"
    ));

    let root = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(root.path()).unwrap();
    let gate = open_gate(root.path(), "encrypted-sync/generation.json");
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let wallet = MemoryWallet::default();
    let mut writes = 0;
    assert_eq!(
        store
            .import_legacy_with(
                decode_legacy_credentials(LEGACY).unwrap(),
                |k| wallet.read_key(k),
                |k, v| {
                    writes += 1;
                    if writes == 2 {
                        return Err(BackendError::new(
                            BackendErrorCode::Persistence,
                            "locked test wallet",
                        ));
                    }
                    wallet.write_key(k, Some(v))
                },
            )
            .unwrap_err()
            .code,
        BackendErrorCode::Persistence
    );
    assert_eq!(gate.generation().unwrap().get(), 0);
    assert!(!gate.recovery_required().unwrap());
    assert!(!store.snapshot().unwrap().legacy_migrated);

    store
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            |k| wallet.read_key(k),
            |k, v| wallet.write_key(k, Some(v)),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 1);
    assert!(store.snapshot().unwrap().legacy_migrated);

    // Repeating an already-completed import must not touch the gate or bump generation.
    store
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            |_| panic!("completed import must not read"),
            |_, _| panic!("completed import must not write"),
        )
        .unwrap();
    assert_eq!(gate.generation().unwrap().get(), 1);
}
