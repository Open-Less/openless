use super::*;

#[test]
fn a_committed_key_missing_from_the_current_vault_is_not_an_empty_form() {
    let error = committed_secret(None).unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Persistence);
    assert!(error.message.contains("original wallet"));
}

fn temporary_store() -> LinuxCredentialStore {
    let root = std::env::temp_dir().join(format!(
        "openless-linux-credential-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    LinuxCredentialStore::open(&root).unwrap()
}

#[tokio::test]
async fn late_wallet_results_can_be_verified_after_restart_without_replaying_them() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    let id = create_channel(&store, ChannelKind::Asr);
    let key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    let late = transactions::unknown();
    store
        .wallet_transaction()
        .unwrap()
        .apply(key.clone(), true, |actual| {
            assert_eq!(actual.key, &key);
            Err(late.clone())
        })
        .unwrap_err();

    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    assert!(store
        .read_with(key.clone(), |_| Ok(None))
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Asr,
                    id
                },
                |_| panic!("an unconfirmed write must prevent blank deletion")
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );
    let Err(error) = store.export_sync_credentials_readonly().await else {
        panic!("an unconfirmed credential must not be uploaded");
    };
    assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);

    let value = store
        .read_with(key.clone(), |_| {
            Ok(Some(SecretValue::new("fixture-late-secret")))
        })
        .unwrap()
        .unwrap();
    assert_eq!(value.expose_secret(), "fixture-late-secret");
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    assert!(store.snapshot().unwrap().uncertain_keys.is_empty());
    assert_eq!(store.snapshot().unwrap().keys, vec![key.clone()]);
    assert!(!std::fs::read_to_string(&store.metadata_path)
        .unwrap()
        .contains("fixture-late-secret"));

    store
        .wallet_transaction()
        .unwrap()
        .apply(key.clone(), false, |_| Err(late))
        .unwrap_err();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    assert!(store
        .read_with(key.clone(), |_| Ok(None))
        .unwrap()
        .is_none());
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    assert!(store.snapshot().unwrap().uncertain_keys.is_empty());
    assert!(store
        .read_with(key, |_| panic!(
            "confirmed removal must not access the wallet"
        ))
        .unwrap()
        .is_none());
}

#[test]
fn interrupted_metadata_commit_preserves_the_intent_and_never_discloses_a_value() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    let key = CredentialKey::new(CredentialNamespace::Marketplace, None, "session").unwrap();
    let backup = directory.path().join("after-rename");
    let result = store
        .wallet_transaction()
        .unwrap()
        .apply(key.clone(), true, |_| {
            // Simulate a filesystem failure between a confirmed native mutation
            // and acknowledgement of the final metadata commit.
            std::fs::rename(&store.metadata_path, &backup).unwrap();
            std::fs::create_dir(&store.metadata_path).unwrap();
            Ok(())
        });
    assert_eq!(result.unwrap_err().code, BackendErrorCode::OutcomeUnknown);
    assert_eq!(store.snapshot().unwrap().uncertain_keys[0].key, key);
    std::fs::remove_dir(&store.metadata_path).unwrap();
    std::fs::rename(backup, &store.metadata_path).unwrap();
    let reopened = LinuxCredentialStore::open(directory.path()).unwrap();
    assert!(reopened
        .read_with(key.clone(), |_| Ok(Some(SecretValue::new("fixture"))))
        .unwrap()
        .is_some());
    assert!(reopened.snapshot().unwrap().keys.contains(&key));
    assert!(!std::fs::read_to_string(&reopened.metadata_path)
        .unwrap()
        .contains("fixture"));
}

#[test]
fn slow_wallet_updates_keep_the_provider_snapshot_live_and_pin_omni_identity() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    store
        .set_active_provider_immediate(ProviderSlot::Omni, "first")
        .unwrap();
    let key = CredentialKey::new(CredentialNamespace::Omni, None, OMNI_API_KEY_ACCOUNT).unwrap();
    let tx = store.wallet_transaction().unwrap();
    tx.apply(key.clone(), true, |selected| {
        assert_eq!(selected.key.provider_id.as_deref(), Some("first"));
        store.set_active_provider_immediate(ProviderSlot::Omni, "second")?;
        assert_eq!(
            store
                .snapshot()?
                .metadata
                .active_provider(ProviderSlot::Omni),
            "second"
        );
        assert!(store
            .read_with(key, |_| panic!("second has no saved credential"))?
            .is_none());
        Ok(())
    })
    .unwrap();
    let state = store.snapshot().unwrap();
    assert_eq!(state.keys[0].provider_id.as_deref(), Some("first"));
    assert_eq!(state.metadata.active_provider(ProviderSlot::Omni), "second");
}

#[test]
fn a_stale_read_cannot_return_a_key_from_a_superseded_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    let key = CredentialKey::new(CredentialNamespace::Marketplace, None, "token").unwrap();
    store
        .wallet_transaction()
        .unwrap()
        .apply(key.clone(), true, |_| Ok(()))
        .unwrap();
    let result = store.read_with(key.clone(), |_| {
        store.wallet_transaction()?.apply(key, false, |_| Ok(()))?;
        Ok(Some(SecretValue::new("no longer current")))
    });
    assert_eq!(result.unwrap_err().code, BackendErrorCode::Busy);
    assert!(store.snapshot().unwrap().keys.is_empty());
}

#[test]
fn slow_commit_allows_metadata_reads_and_failed_commits_do_not_publish() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    let writer = store.clone();
    let (entered, ready) = std::sync::mpsc::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        writer.update_metadata(|next| {
            next.legacy_migrated = true;
            entered.send(()).unwrap();
            paused
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            Err::<(), _>(BackendError::new(
                BackendErrorCode::Persistence,
                "synthetic write failure",
            ))
        })
    });
    ready
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    assert!(!store.state.try_lock().unwrap().legacy_migrated);
    resume.send(()).unwrap();
    assert!(thread.join().unwrap().is_err());
    assert!(!store.state.lock().unwrap().legacy_migrated);
    assert!(!store.metadata_path.exists());
}

#[tokio::test]
async fn deleting_a_key_cannot_race_its_metadata_read_or_block_other_edits_forever() {
    let directory = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(directory.path()).unwrap();
    let key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some("channel".into()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    store
        .update_metadata(|state| {
            state.keys.push(key.clone());
            Ok(())
        })
        .unwrap();
    let writer = store.clone();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    let task = tokio::task::spawn_blocking(move || {
        writer.update_metadata(|next| {
            next.keys.clear();
            let _ = entered.send(());
            paused.recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(())
        })
    });
    ready.await.unwrap();
    let error = store.read(key.clone()).await.unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert!(error.retryable);
    let error = store
        .set_active_provider(ProviderSlot::Asr, "other".into())
        .await
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    resume.send(()).unwrap();
    task.await.unwrap().unwrap();
    assert!(store.read(key).await.unwrap().is_none());
}

fn create_channel(store: &LinuxCredentialStore, kind: ChannelKind) -> String {
    let ChannelMutationResult::Created(id) = store
        .mutate_channel_with(
            ChannelMutation::Create {
                kind,
                provider_type: "openai-compatible".into(),
                name: String::new(),
            },
            |_| panic!("creation must not delete secrets"),
        )
        .unwrap()
    else {
        panic!("expected channel creation");
    };
    id
}

#[test]
fn deleting_a_channel_removes_its_credential_keys() {
    let store = temporary_store();
    let id = create_channel(&store, ChannelKind::Asr);
    let llm_id = create_channel(&store, ChannelKind::Llm);
    assert_eq!(id, llm_id);
    let asr_key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    let asr_endpoint = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_ENDPOINT_ACCOUNT,
    )
    .unwrap();
    let llm_key =
        CredentialKey::new(CredentialNamespace::Llm, Some(llm_id), LLM_API_KEY_ACCOUNT).unwrap();
    let mut vault = std::collections::HashMap::from([
        (asr_key.clone(), SecretValue::new("fixture-asr")),
        (
            asr_endpoint.clone(),
            SecretValue::new("https://asr.example/v1"),
        ),
        (llm_key.clone(), SecretValue::new("fixture-llm")),
    ]);
    store
        .update_metadata(|state| {
            state.keys = vault.keys().cloned().collect();
            Ok(())
        })
        .unwrap();
    store
        .mutate_channel_with(
            ChannelMutation::Delete {
                kind: ChannelKind::Asr,
                id: id.clone(),
            },
            |key| {
                vault.remove(key.key);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(store.state.lock().unwrap().keys, vec![llm_key.clone()]);
    assert_eq!(vault.len(), 1);
    assert!(vault.contains_key(&llm_key));
    assert_eq!(create_channel(&store, ChannelKind::Asr), id);
    assert!(!vault.contains_key(&asr_key));
    assert!(!vault.contains_key(&asr_endpoint));
    let reopened = LinuxCredentialStore::open(store.metadata_path.parent().unwrap()).unwrap();
    assert_eq!(reopened.state.lock().unwrap().keys, vec![llm_key]);
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[test]
fn failed_channel_deletion_remains_retryable_and_blank_checks_are_namespace_scoped() {
    let store = temporary_store();
    let id = create_channel(&store, ChannelKind::Asr);
    create_channel(&store, ChannelKind::Llm);
    let asr_key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    let llm_key = CredentialKey::new(
        CredentialNamespace::Llm,
        Some(id.clone()),
        LLM_API_KEY_ACCOUNT,
    )
    .unwrap();
    let asr_endpoint = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_ENDPOINT_ACCOUNT,
    )
    .unwrap();
    let mut vault = std::collections::HashMap::from([
        (asr_key.clone(), SecretValue::new("fixture-key")),
        (
            asr_endpoint.clone(),
            SecretValue::new("https://asr.example/v1"),
        ),
    ]);
    store
        .update_metadata(|state| {
            state.keys = vec![asr_key.clone(), asr_endpoint.clone(), llm_key];
            Ok(())
        })
        .unwrap();
    let mutation = ChannelMutation::Delete {
        kind: ChannelKind::Asr,
        id: id.clone(),
    };
    let before = std::fs::read(&store.metadata_path).unwrap();
    assert!(store
        .mutate_channel_with(mutation.clone(), |key| {
            if key.key == &asr_endpoint {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "locked test vault",
                ));
            }
            vault.remove(key.key);
            Ok(())
        })
        .is_err());
    assert!(!vault.contains_key(&asr_key));
    assert!(vault.contains_key(&asr_endpoint));
    assert_ne!(std::fs::read(&store.metadata_path).unwrap(), before);
    let reopened = LinuxCredentialStore::open(store.metadata_path.parent().unwrap()).unwrap();
    assert!(!reopened.snapshot().unwrap().keys.contains(&asr_key));
    assert!(reopened.snapshot().unwrap().keys.contains(&asr_endpoint));
    assert_eq!(
        store
            .state
            .lock()
            .unwrap()
            .metadata
            .list_channels(ChannelKind::Asr)
            .len(),
        1
    );
    store
        .mutate_channel_with(mutation, |key| {
            vault.remove(key.key);
            Ok(())
        })
        .unwrap();
    assert!(vault.is_empty());
    assert_eq!(create_channel(&store, ChannelKind::Asr), id);
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Asr,
                    id
                },
                |_| panic!("blank channel has no secret to remove")
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(true)
    );
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

const LEGACY: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../crates/core/tests/fixtures/credentials-legacy-v2.json"
));

#[test]
fn legacy_migration_without_host_home_never_reads_credential_sources() {
    let store = temporary_store();
    store
        .migrate_legacy_with(
            None,
            |_| panic!("no home was supplied; legacy vault must not be read"),
            |_| panic!("no home was supplied; legacy file must not be read"),
            |_| panic!("no home was supplied; destination vault must not be read"),
            |_, _| panic!("no home was supplied; destination vault must not be written"),
        )
        .unwrap();
    assert!(!store.metadata_path.exists());
    assert!(!store.state.lock().unwrap().legacy_migrated);
}

#[test]
fn legacy_source_precedence_preserves_files_and_retries_unavailable_chunks() {
    use openless_core::credentials_legacy::LEGACY_CREDENTIAL_ACCOUNT;
    let store = temporary_store();
    let manifest = r#"{"openless_credentials_storage":"chunked","version":1,"chunks":1}"#;
    assert!(
        store
            .migrate_legacy_with(
                Some(store.metadata_path.parent().unwrap()),
                |account| Ok(
                    (account == LEGACY_CREDENTIAL_ACCOUNT).then(|| SecretValue::new(manifest))
                ),
                |_| panic!("incomplete vault must not fall back to an older file"),
                |_| Ok(None),
                |_, _| panic!("incomplete vault must not write destination"),
            )
            .is_err()
    );
    assert!(!store.state.lock().unwrap().legacy_migrated);
    store
        .migrate_legacy_with(
            Some(store.metadata_path.parent().unwrap()),
            |account| {
                Ok(match account {
                    LEGACY_CREDENTIAL_ACCOUNT => Some(SecretValue::new(manifest)),
                    "credentials.v1.chunk.0" => Some(SecretValue::new(LEGACY)),
                    _ => None,
                })
            },
            |_| panic!("complete vault has precedence over a stale file"),
            |_| Ok(None),
            |_, _| Ok(()),
        )
        .unwrap();
    assert!(store.state.lock().unwrap().legacy_migrated);
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());

    let store = temporary_store();
    let legacy_home = store.metadata_path.parent().unwrap().join("supplied-home");
    let legacy_dir = env!("OPENLESS_BUILD_LEGACY_DIR");
    let legacy_path = legacy_home.join(legacy_dir).join("credentials.json");
    if legacy_dir != ".openless" {
        let official = legacy_home.join(".openless");
        std::fs::create_dir_all(&official).unwrap();
        std::fs::write(official.join("credentials.json"), "unrelated installation").unwrap();
        assert!(read_legacy_file(&legacy_home).unwrap().is_none());
    }
    std::fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
    std::fs::write(&legacy_path, LEGACY).unwrap();
    store
        .migrate_legacy_with(
            Some(&legacy_home),
            |_| Ok(None),
            |home_dir| {
                assert_eq!(home_dir, legacy_home);
                read_legacy_file(home_dir)
            },
            |_| Ok(None),
            |_, _| Ok(()),
        )
        .unwrap();
    assert_eq!(std::fs::read_to_string(&legacy_path).unwrap(), LEGACY);
    assert_eq!(store.state.lock().unwrap().keys.len(), 24);
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[tokio::test]
async fn uncommitted_vault_entries_are_not_visible_to_runtime_readers() {
    let store = temporary_store();
    let key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some("shared".into()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    assert!(store.read(key).await.unwrap().is_none());
}

#[test]
fn legacy_import_retries_partial_writes_and_preserves_existing_configuration() {
    use openless_core::credentials_legacy::decode_legacy_credentials;
    let store = temporary_store();
    let current = ChannelSummary {
        id: "shared".into(),
        name: "Current settings".into(),
        provider_type: "custom".into(),
        enabled: true,
        order: 0,
        last_test: None,
    };
    store
        .update_metadata(|state| {
            state.metadata =
                CredentialMetadata::from_parts(vec![], vec![current], "", "shared", "", 1);
            Ok(())
        })
        .unwrap();
    let vault = std::cell::RefCell::new(std::collections::HashMap::new());
    let read = |key: WalletKey<'_>| Ok(vault.borrow().get(key.key).cloned());
    let mut writes = 0;
    assert!(store
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            read,
            |key, value| {
                writes += 1;
                if writes == 2 {
                    return Err(BackendError::new(
                        BackendErrorCode::Persistence,
                        "locked test vault",
                    ));
                }
                vault.borrow_mut().insert(key.key.clone(), value.clone());
                Ok(())
            }
        )
        .is_err());
    assert!(!store.state.lock().unwrap().legacy_migrated);
    assert!(store.state.lock().unwrap().keys.is_empty());
    assert_eq!(vault.borrow().len(), 1);
    let mut writes = 0;
    store
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            read,
            |key, value| {
                writes += 1;
                vault.borrow_mut().insert(key.key.clone(), value.clone());
                Ok(())
            },
        )
        .unwrap();
    assert!(vault
        .borrow()
        .keys()
        .all(|key| key.namespace != CredentialNamespace::Llm));
    assert_eq!(vault.borrow().len(), 19);
    assert_eq!(writes, 18);
    let reopened = LinuxCredentialStore::open(store.metadata_path.parent().unwrap()).unwrap();
    let state = reopened.state.lock().unwrap();
    assert!(state.legacy_migrated);
    assert_eq!(
        state.metadata.list_channels(ChannelKind::Llm)[0].name,
        "Current settings"
    );
    assert_eq!(
        state.metadata.list_channels(ChannelKind::Llm)[0].provider_type,
        "custom"
    );
    assert_eq!(state.metadata.active_provider(ProviderSlot::Asr), "shared");
    assert_eq!(
        state.metadata.active_provider(ProviderSlot::Omni),
        "bailian"
    );
    drop(state);
    reopened
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            |_| panic!("completed import must not read vault"),
            |_, _| panic!("completed import must not write vault"),
        )
        .unwrap();
    assert!(!std::fs::read_to_string(&store.metadata_path)
        .unwrap()
        .contains("fixture-"));
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[test]
fn legacy_import_marks_success_only_after_metadata_commit() {
    use openless_core::credentials_legacy::decode_legacy_credentials;
    let store = temporary_store();
    std::fs::create_dir_all(&store.metadata_path).unwrap();
    let vault = std::cell::RefCell::new(std::collections::HashMap::new());
    let read = |key: WalletKey<'_>| Ok(vault.borrow().get(key.key).cloned());
    assert!(store
        .import_legacy_with(
            decode_legacy_credentials(LEGACY).unwrap(),
            read,
            |key, value| {
                vault.borrow_mut().insert(key.key.clone(), value.clone());
                Ok(())
            }
        )
        .is_err());
    assert_eq!(vault.borrow().len(), 24);
    assert!(!store.state.lock().unwrap().legacy_migrated);
    std::fs::remove_dir(&store.metadata_path).unwrap();
    store
        .import_legacy_with(decode_legacy_credentials(LEGACY).unwrap(), read, |_, _| {
            panic!("retry must preserve previously written secrets")
        })
        .unwrap();
    assert_eq!(store.state.lock().unwrap().keys.len(), 24);
    assert!(store.state.lock().unwrap().legacy_migrated);
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[tokio::test]
async fn disabled_channels_do_not_restore_stale_preferences_in_status() {
    let store = temporary_store();
    let ChannelMutationResult::Created(id) = store
        .mutate_channel(ChannelMutation::Create {
            kind: ChannelKind::Asr,
            provider_type: "tencent-cloud".into(),
            name: "Cloud".into(),
        })
        .await
        .unwrap()
    else {
        panic!("expected created channel")
    };
    store
        .mutate_channel(ChannelMutation::SetEnabled {
            kind: ChannelKind::Asr,
            id,
            enabled: false,
        })
        .await
        .unwrap();
    let llm = create_channel(&store, ChannelKind::Llm);
    store
        .mutate_channel(ChannelMutation::SetEnabled {
            kind: ChannelKind::Llm,
            id: llm,
            enabled: false,
        })
        .await
        .unwrap();
    let reopened = LinuxCredentialStore::open(store.metadata_path.parent().unwrap()).unwrap();
    let status = reopened
        .status(UserPreferences {
            active_asr_provider: "local-qwen3-mlx".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(status.active_asr_provider.is_empty());
    assert!(status.active_llm_provider.is_empty());
    assert!(reopened
        .active_provider(ProviderSlot::Asr)
        .await
        .unwrap()
        .is_empty());
    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[tokio::test]
async fn metadata_round_trips_without_secret_values() {
    let root = std::env::temp_dir().join(format!(
        "openless-linux-credential-metadata-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let store = LinuxCredentialStore::open(&root).unwrap();
    store
        .set_active_provider(ProviderSlot::Asr, "local-qwen".into())
        .await
        .unwrap();
    let ChannelMutationResult::Created(created) = store
        .mutate_channel(ChannelMutation::Create {
            kind: ChannelKind::Asr,
            provider_type: "openai-compatible".into(),
            name: "Primary".into(),
        })
        .await
        .unwrap()
    else {
        panic!("expected created channel")
    };

    let reopened = LinuxCredentialStore::open(&root).unwrap();
    assert_eq!(
        reopened.active_provider(ProviderSlot::Asr).await.unwrap(),
        created
    );
    assert_eq!(
        reopened
            .list_channels(ChannelKind::Asr)
            .await
            .unwrap()
            .len(),
        1
    );
    let persisted = std::fs::read_to_string(root.join("credential-metadata.json")).unwrap();
    assert!(!persisted.contains("secret"));
    assert!(!persisted.contains("password"));
    let preferences = UserPreferences {
        multimodal_pipeline_enabled: false,
        pipeline_mode: openless_core::shared_types::PipelineMode::Multimodal,
        ..Default::default()
    };
    assert_eq!(
        reopened.status(preferences).await.unwrap().pipeline_mode,
        openless_core::shared_types::PipelineMode::Traditional
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn context_window_key_allows_blank_llm_draft_cleanup_and_removes_its_wallet_entry() {
    let account = openless_core::llm_protocol::CONTEXT_WINDOW_ACCOUNT;
    let store = temporary_store();
    let draft = create_channel(&store, ChannelKind::Llm);
    let draft_key =
        CredentialKey::new(CredentialNamespace::Llm, Some(draft.clone()), account).unwrap();
    let mut vault = std::collections::HashMap::from([(draft_key.clone(), SecretValue::new("5"))]);
    store
        .update_metadata(|state| {
            state.keys = vec![draft_key.clone()];
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Llm,
                    id: draft.clone(),
                },
                |key| {
                    vault.remove(key.key);
                    Ok(())
                },
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(true)
    );
    assert!(vault.is_empty());
    let reopened = LinuxCredentialStore::open(store.metadata_path.parent().unwrap()).unwrap();
    assert!(reopened.snapshot().unwrap().keys.is_empty());
    assert!(reopened
        .snapshot()
        .unwrap()
        .metadata
        .list_channels(ChannelKind::Llm)
        .is_empty());

    // Reusing the deleted draft id must not resurrect any orphaned key.
    assert_eq!(create_channel(&store, ChannelKind::Llm), draft);
    assert!(!store
        .snapshot()
        .unwrap()
        .keys
        .iter()
        .any(|key| key == &draft_key));

    // A non-default companion credential keeps the draft alive without touching the wallet.
    let kept = create_channel(&store, ChannelKind::Llm);
    let kept_context =
        CredentialKey::new(CredentialNamespace::Llm, Some(kept.clone()), account).unwrap();
    let kept_secret = CredentialKey::new(
        CredentialNamespace::Llm,
        Some(kept.clone()),
        LLM_API_KEY_ACCOUNT,
    )
    .unwrap();
    store
        .update_metadata(|state| {
            state.keys = vec![kept_context.clone(), kept_secret.clone()];
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Llm,
                    id: kept.clone(),
                },
                |_| panic!("non-blank draft must not remove wallet keys"),
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );

    // An unresolved write intent for the context window key still prevents blank cleanup.
    let uncertain = create_channel(&store, ChannelKind::Llm);
    let uncertain_key =
        CredentialKey::new(CredentialNamespace::Llm, Some(uncertain.clone()), account).unwrap();
    store
        .wallet_transaction()
        .unwrap()
        .apply(uncertain_key, true, |_| Err(transactions::unknown()))
        .unwrap_err();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Llm,
                    id: uncertain,
                },
                |_| panic!("uncertain intent must prevent blank cleanup"),
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );

    // A named draft carrying only the context window key is not blank.
    let named = create_channel(&store, ChannelKind::Llm);
    let named_key =
        CredentialKey::new(CredentialNamespace::Llm, Some(named.clone()), account).unwrap();
    store
        .mutate_channel_with(
            ChannelMutation::Rename {
                kind: ChannelKind::Llm,
                id: named.clone(),
                name: "Configured".into(),
            },
            |_| panic!("rename must not remove wallet keys"),
        )
        .unwrap();
    store
        .update_metadata(|state| {
            state.keys.push(named_key);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Llm,
                    id: named,
                },
                |_| panic!("named draft must not remove wallet keys"),
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );

    // Non-LLM channels never ignore the LLM context window account name.
    let asr = create_channel(&store, ChannelKind::Asr);
    let asr_key = CredentialKey::new(CredentialNamespace::Asr, Some(asr.clone()), account).unwrap();
    store
        .update_metadata(|state| {
            state.keys.push(asr_key);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .mutate_channel_with(
                ChannelMutation::DeleteIfBlank {
                    kind: ChannelKind::Asr,
                    id: asr,
                },
                |_| panic!("ASR channel must not ignore an unknown account key"),
            )
            .unwrap(),
        ChannelMutationResult::DeletedIfBlank(false)
    );

    let _ = std::fs::remove_dir_all(store.metadata_path.parent().unwrap());
}

#[test]
fn confirmed_delete_checks_identity_before_removal_and_blocks_rebinding_until_commit() {
    let dir = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(dir.path()).unwrap();
    let kind = ChannelKind::Asr;
    let id = create_channel(&store, kind);
    let key = CredentialKey::new(
        CredentialNamespace::Asr,
        Some(id.clone()),
        ASR_API_KEY_ACCOUNT,
    )
    .unwrap();
    store
        .update_metadata(|state| {
            state.keys.push(key.clone());
            Ok(())
        })
        .unwrap();
    let target = store
        .snapshot()
        .unwrap()
        .metadata
        .list_channels(kind)
        .remove(0);
    let mut stale = target.clone();
    stale.name = "obsolete".into();
    let before = std::fs::read(&store.metadata_path).unwrap();
    let error = store
        .mutate_channel_with(
            ChannelMutation::DeleteMatching {
                kind,
                target: stale,
            },
            |_| panic!("a stale confirmation must never remove a wallet entry"),
        )
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert_eq!(std::fs::read(&store.metadata_path).unwrap(), before);

    let mut removed = false;
    store
        .mutate_channel_with(ChannelMutation::DeleteMatching { kind, target }, |wallet| {
            assert_eq!(wallet.key, &key);
            let rename = ChannelMutation::Rename {
                kind,
                id: id.clone(),
                name: "race".into(),
            };
            let result = store.mutate_channel_with(rename, |_| unreachable!());
            assert_eq!(result.unwrap_err().code, BackendErrorCode::Busy);
            removed = true;
            Ok(())
        })
        .unwrap();
    assert!(removed);
    assert!(store
        .snapshot()
        .unwrap()
        .metadata
        .list_channels(kind)
        .is_empty());
}
