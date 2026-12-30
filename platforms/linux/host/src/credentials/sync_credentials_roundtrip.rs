use super::*;
use openless_core::credentials::ExclusivePermit;

#[test]
fn restore_omni_channels_without_an_active_item_roundtrips_after_reload() {
    use openless_core::credentials::{
        SyncChannel, SyncCredentialRecord, SyncCredentials, SyncNamespace,
    };
    let root = std::env::temp_dir().join(format!("openless-omni-restore-{}", uuid::Uuid::new_v4()));
    openless_adapters_storage::filesystem::install();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = LinuxCredentialStore::open(&root).unwrap();
    let gate =
        openless_core::credentials::SyncWriteGate::open(root.join("generation.json")).unwrap();
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let permit = gate.try_exclusive().unwrap();
    let mut snapshot = SyncCredentials {
        channels: vec![],
        credentials: vec![],
    };
    for id in ["omni-one", "omni-two"] {
        snapshot.channels.push(SyncChannel {
            id: id.into(),
            namespace: SyncNamespace::Omni,
            provider_type: id.into(),
            name: id.into(),
            enabled: true,
            order: snapshot.channels.len() as u32,
            active: false,
            configuration: Default::default(),
        });
        snapshot.credentials.push(SyncCredentialRecord {
            channel_id: id.into(),
            namespace: SyncNamespace::Omni,
            accounts: Default::default(),
        });
    }
    for selected in [true, false] {
        snapshot.channels[0].active = selected;
        runtime
            .block_on(store.replace_sync_credentials(snapshot.clone(), &permit))
            .unwrap();
        let reopened = LinuxCredentialStore::open(&root).unwrap();
        let actual = runtime
            .block_on(reopened.export_sync_credentials_readonly())
            .unwrap();
        assert_eq!(actual.channels, snapshot.channels);
        assert_eq!(actual.credentials, snapshot.credentials);
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Start a separate desktop login session. Never use the developer's
/// session bus, account, home, or real marketplace token.
#[test]
#[ignore = "requires dbus-run-session, gnome-keyring, gdbus and secret-tool"]
fn private_wallet_roundtrip() {
    const TEST: &str = "credentials::sync_credentials_roundtrip::private_wallet_roundtrip";
    if std::env::var("OPENLESS_PRIVATE_WALLET_TEST").as_deref() == Ok(TEST) {
        assert_eq!(std::env::var_os("TMPDIR"), std::env::var_os("HOME"));
        assert_eq!(
            std::env::var_os("XDG_RUNTIME_DIR"),
            std::env::var_os("HOME")
        );
        assert!(std::env::var("HOME")
            .unwrap()
            .contains("openless-private-wallet-"));
        assert_eq!(
            crate::linux_access::probe_session().0,
            crate::linux_access::KeyringState::Ready
        );
        // Independent libsecret creates and reads the same legacy identity.
        let existing = read_account("openless.fixture", "legacy").unwrap().unwrap();
        assert_eq!(existing.expose_secret(), "legacy-value");
        write_account(
            "openless.fixture",
            "legacy",
            Some(&SecretValue::new("updated-value")),
        )
        .unwrap();
        let output = std::process::Command::new("secret-tool")
            .args([
                "lookup",
                "service",
                "openless.fixture",
                "username",
                "legacy",
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"updated-value");
        write_account("openless.fixture", "legacy", None).unwrap();
        assert!(read_account("openless.fixture", "legacy")
            .unwrap()
            .is_none());
        secret_service_round_trip_preserves_secret_boundary();
        export_replace_roundtrip_keeps_channels_and_secrets();
        replace_keeps_marketplace_token_visible();
        protected_sync_accounts_roundtrip();
        return;
    }

    let home = tempfile::Builder::new()
        .prefix("openless-private-wallet-")
        .tempdir()
        .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(home.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let status = std::process::Command::new("timeout")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .env("XDG_RUNTIME_DIR", home.path())
        .env("OPENLESS_PRIVATE_WALLET_TEST", TEST)
        .args(["50", "dbus-run-session", "--", "bash", "-euc", r#"
            printf fixture | gnome-keyring-daemon --unlock --components=secrets --foreground >/dev/null &
            wallet=$!
            trap 'kill "$wallet" 2>/dev/null || true; wait "$wallet" || true' EXIT
            for i in {1..60}; do
                if gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
                    --method org.freedesktop.DBus.NameHasOwner org.freedesktop.secrets | grep -q true; then
                    break
                fi
                sleep .05
            done
            printf legacy-value | secret-tool store --label=OpenLess-fixture service openless.fixture username legacy
            set -o pipefail
            "$1" --ignored --exact "$OPENLESS_PRIVATE_WALLET_TEST" --show-output --format pretty | tee "$HOME/contract.log"
            grep -Fqx "test $OPENLESS_PRIVATE_WALLET_TEST ... ok" "$HOME/contract.log"
        "#, "private-wallet"])
        .arg(std::env::current_exe().unwrap())
        .status().unwrap();
    assert!(
        status.success(),
        "private Secret Service fixture failed: {status}"
    );
}

// This check shares the private session above. It never opens a user's wallet.
#[tokio::main(flavor = "current_thread")]
async fn secret_service_round_trip_preserves_secret_boundary() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let store = LinuxCredentialStore::open(root).expect("open Linux credential store");
    let key = CredentialKey::new(
        CredentialNamespace::Application,
        Some("secret-service-contract".to_string()),
        "round-trip",
    )
    .unwrap();
    let secret = "openless-secret-service-contract";

    store
        .write(key.clone(), SecretValue::new(secret))
        .await
        .expect("write credential through Secret Service");
    let read = store
        .read(key.clone())
        .await
        .expect("read credential through Secret Service")
        .expect("credential should exist after write");
    assert_eq!(read.expose_secret(), secret);

    let metadata = std::fs::read_to_string(root.join("credential-metadata.json"))
        .expect("read non-secret credential metadata");
    assert!(!metadata.contains(secret));
    assert!(!metadata.contains("SecretValue"));

    store
        .remove(key.clone())
        .await
        .expect("remove credential through Secret Service");
    assert!(store
        .read(key)
        .await
        .expect("read removed credential")
        .is_none());
}

fn export_replace_roundtrip_keeps_channels_and_secrets() {
    let root = std::env::temp_dir().join(format!(
        "openless-linux-sync-roundtrip-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let store = LinuxCredentialStore::open(&root).unwrap();
    let created = store
        .mutate_channel_with(
            ChannelMutation::Create {
                kind: ChannelKind::Llm,
                provider_type: "openai-compatible".into(),
                name: "test".into(),
            },
            |_| Ok(()),
        )
        .unwrap();
    let ChannelMutationResult::Created(channel_id) = created else {
        panic!("expected create");
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime
        .block_on(
            store.write(
                CredentialKey::new(
                    CredentialNamespace::Llm,
                    Some(channel_id.clone()),
                    "ark.api_key",
                )
                .unwrap(),
                SecretValue::new("sk-test-roundtrip"),
            ),
        )
        .unwrap();

    openless_adapters_storage::filesystem::install();
    let gate =
        openless_core::credentials::SyncWriteGate::open(root.join("generation.json")).unwrap();
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let permit: ExclusivePermit = gate.try_exclusive().unwrap();
    let snapshot = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(store.export_sync_credentials(&permit))
        .expect("export must succeed");
    assert!(
        !snapshot.channels.is_empty(),
        "export must contain channels"
    );
    assert!(
        !snapshot.credentials.is_empty(),
        "export must contain credentials"
    );

    runtime
        .block_on(store.replace_sync_credentials(snapshot.clone(), &permit))
        .expect("replace must succeed");

    let again = runtime
        .block_on(store.export_sync_credentials(&permit))
        .expect("re-export must succeed");
    assert_eq!(
        snapshot.channels.len(),
        again.channels.len(),
        "channel count must survive replace"
    );
    assert_eq!(
        snapshot.credentials, again.credentials,
        "credentials must round-trip byte for byte (restore verification relies on it)"
    );
    assert_eq!(
        snapshot.channels, again.channels,
        "channel records must round-trip field by field (including configuration)"
    );

    let key =
        CredentialKey::new(CredentialNamespace::Llm, Some(channel_id), "ark.api_key").unwrap();
    let state = store.snapshot().unwrap();
    let account = state.wallet_key(&key);
    assert!(account.generation.is_some());
    assert!(store
        .secrets
        .read_key(WalletKey {
            key: &key,
            generation: None
        })
        .unwrap()
        .is_none());
    store.secrets.write_key(account, None).unwrap();
    let Err(missing) = runtime.block_on(store.export_sync_credentials(&permit)) else {
        panic!("missing committed key produced an empty account")
    };
    assert_eq!(missing.code, BackendErrorCode::Persistence);
    store
        .secrets
        .write_key(account, Some(&SecretValue::new("fixture-present")))
        .unwrap();
    let mut cleared = snapshot;
    for record in &mut cleared.credentials {
        record.accounts.clear();
    }
    runtime
        .block_on(store.replace_sync_credentials(cleared, &permit))
        .unwrap();
    assert!(store.secrets.read_key(account).unwrap().is_none());
    assert!(!LinuxCredentialStore::open(&root)
        .unwrap()
        .snapshot()
        .unwrap()
        .keys
        .contains(&key));
}

fn replace_keeps_marketplace_token_visible() {
    let root = std::env::temp_dir().join(format!(
        "openless-linux-sync-preserve-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let store = LinuxCredentialStore::open(&root).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let token_key = CredentialKey::new(
        CredentialNamespace::Marketplace,
        None,
        openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
    )
    .unwrap();
    runtime
        .block_on(store.write(token_key.clone(), SecretValue::new("gho_test")))
        .unwrap();

    openless_adapters_storage::filesystem::install();
    let gate =
        openless_core::credentials::SyncWriteGate::open(root.join("generation.json")).unwrap();
    store.bind_sync_gate(Arc::clone(&gate)).unwrap();
    let permit: ExclusivePermit = gate.try_exclusive().unwrap();
    let empty = openless_core::credentials::SyncCredentials {
        channels: Vec::new(),
        credentials: Vec::new(),
    };
    runtime
        .block_on(store.replace_sync_credentials(empty, &permit))
        .unwrap();

    let value = runtime
        .block_on(store.read(token_key))
        .unwrap()
        .expect("Marketplace token must stay visible");
    assert_eq!(value.expose_secret(), "gho_test");
}

fn protected_sync_accounts_roundtrip() {
    use openless_core::credentials::SyncSecretAccount;
    let dir = tempfile::tempdir().unwrap();
    let store = LinuxCredentialStore::open(dir.path()).unwrap();
    let journal = format!("cloud-sync.e2ee.local.{}", "0123456789abcdef".repeat(4));
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        for name in [
            "sync.device_seed",
            "sync.dav_password",
            "sync.session_token",
            &journal,
        ] {
            let account = SyncSecretAccount::new(name).unwrap();
            let secret = SecretValue::new(format!("  fixture-{name}\n"));
            store
                .write_sync_secret(account.clone(), secret.clone())
                .await
                .unwrap();
            assert_eq!(
                read_account(KEYRING_SERVICE, name).unwrap(),
                Some(secret.clone())
            );
            assert_eq!(
                store.read_sync_secret(account.clone()).await.unwrap(),
                Some(secret)
            );
            store.remove_sync_secret(account.clone()).await.unwrap();
            store.remove_sync_secret(account.clone()).await.unwrap();
            assert!(store.read_sync_secret(account).await.unwrap().is_none());
        }
    });
    assert!(!store.metadata_path.exists());
    assert!(!dir.path().join("credentials.encrypted").exists());
}
