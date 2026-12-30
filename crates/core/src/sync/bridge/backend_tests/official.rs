use super::*;
use crate::{sync::TEST_BROKER_ORIGIN, SecretValue, MARKETPLACE_GITHUB_TOKEN_ACCOUNT};

#[tokio::test]
async fn github_login_survives_official_revocation_and_custom_bearer_probe() {
    let server = Dav::start().await;
    let device = Device::new().await;
    let backend = &device.backend;
    let credentials = &device.credentials;
    credentials.secrets.lock().insert(
        MARKETPLACE_GITHUB_TOKEN_ACCOUNT.into(),
        SecretValue::new("fixture-github"),
    );
    let origin = server.url.trim_end_matches("/fixture/").to_owned();
    TEST_BROKER_ORIGIN
        .scope(origin, async {
            let status = backend
                .sync_configure_official([SyncScope::Core].into())
                .await
                .unwrap();
            assert_eq!(status.mode, SyncMode::OfficialWebDav);
            assert!(credentials
                .secrets
                .lock()
                .contains_key("sync.session_token"));
            let fresh = backend
                .sync_configure_official(status.scopes)
                .await
                .unwrap();
            assert_eq!(fresh.mode, SyncMode::OfficialWebDav);
            let result = backend.sync_disconnect(true).await.unwrap();
            assert!(result.warning_code.is_none());
            assert!(server.revoked.load(std::sync::atomic::Ordering::Acquire));
            assert!(!credentials
                .secrets
                .lock()
                .contains_key("sync.session_token"));
            assert!(backend.github_auth_status().await.unwrap().signed_in);
        })
        .await;
    let probe = backend
        .sync_probe_webdav(server.url.clone(), String::new(), "custom-token".into())
        .await
        .unwrap();
    assert_eq!(probe, ProbeState::Passed);
    assert_eq!(backend.sync_status().unwrap().mode, SyncMode::Disabled);
    assert!(backend.github_auth_status().await.unwrap().signed_in);
    backend.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn locked_seed_requires_passphrase_and_sync_futures_are_send() {
    let dav = Dav::start().await;
    let device = Device::new().await;
    let backend = &device.backend;
    configure(backend, &dav).await;
    let phrase = "device-local-passphrase";
    let created = backend
        .sync_create_vault(Some(phrase.into()))
        .await
        .unwrap();
    assert_eq!(created.status.state, SyncState::Ready);
    assert!(device.credentials.secrets.lock()["sync.device_seed"]
        .expose_secret()
        .starts_with("locked."));
    backend.sync_lock().await.unwrap();
    assert!(backend.sync_now().await.is_err());
    assert!(backend
        .sync_unlock("incorrect-password".into())
        .await
        .is_err());
    assert_eq!(backend.sync_status().unwrap().state, SyncState::Locked);
    backend.sync_unlock(phrase.into()).await.unwrap();
    backend
        .sync_change_local_passphrase(Some(phrase.into()), None)
        .await
        .unwrap();
    backend.sync_lock().await.unwrap();
    backend.sync_unlock(String::new()).await.unwrap();
    fn require_send<T: Send>(value: T) -> T {
        value
    }
    let status = require_send(backend.sync_now()).await.unwrap();
    assert_eq!(status.state, SyncState::Ready);
    backend.sync_disconnect(true).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn local_ui_preferences_use_revision_cas_without_marketplace_or_sync() {
    let device = Device::new().await;
    let backend = &device.backend;
    let first = backend.sync_ui_preferences_snapshot().await.unwrap();
    assert!(first.preferences.is_none());
    backend
        .sync_set_ui_preferences_checked("zh-CN".into(), "medium".into(), first.revision.clone())
        .await
        .unwrap();
    let saved = backend.sync_ui_preferences_snapshot().await.unwrap();
    assert!(saved.revision.is_some());
    assert_eq!(
        serde_json::to_value(saved.preferences).unwrap()["fontScale"],
        "medium"
    );
    assert!(backend
        .sync_set_ui_preferences_checked("en".into(), "large".into(), first.revision)
        .await
        .is_err());
    assert_eq!(
        saved.revision,
        backend
            .sync_ui_preferences_snapshot()
            .await
            .unwrap()
            .revision
    );
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn workspace_rejects_stale_interface_writes() {
    use crate::api::workspace::Refresh;
    use openless_application::desktop_files::InterfaceBoot;

    let device = Device::new().await;
    let core = std::sync::Arc::new(device.backend);
    let initial = core
        .clone()
        .workspace_snapshot(Refresh::All)
        .await
        .unwrap()
        .interface
        .unwrap();
    assert_eq!(initial.boot, InterfaceBoot::default());
    let requested = InterfaceBoot {
        locale: "en".into(),
        scale: "medium".into(),
    };
    let revision = core
        .commit_interface(requested.clone(), initial.revision.clone())
        .await
        .unwrap();
    assert!(revision.is_some());
    let saved = core
        .clone()
        .workspace_snapshot(Refresh::All)
        .await
        .unwrap()
        .interface
        .unwrap();
    assert_eq!(saved.boot, requested);
    assert_eq!(saved.revision, revision);
    assert!(core
        .commit_interface(InterfaceBoot::default(), initial.revision)
        .await
        .is_err());
    let latest = core
        .clone()
        .workspace_snapshot(Refresh::All)
        .await
        .unwrap()
        .interface
        .unwrap();
    assert_eq!(latest.revision, revision);
    assert_eq!(latest.boot, saved.boot);
    assert_eq!(InterfaceBoot::load(core.data_dir()), Some(saved.boot));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn stale_instance_and_interrupted_cleanup_cannot_rebind_the_old_device() {
    let dav = Dav::start().await;
    let device = Device::new().await;
    let stale = device.reopen().await;
    let backend = &device.backend;
    configure(backend, &dav).await;
    let created = backend.sync_create_vault(None).await.unwrap();
    assert_eq!(
        stale.sync_disconnect(true).await.unwrap_err().message,
        "stale_binding"
    );
    assert_eq!(
        backend.sync_now().await.unwrap().device_id,
        created.status.device_id
    );
    device
        .credentials
        .fail_remove
        .store(true, std::sync::atomic::Ordering::Release);
    assert_eq!(
        backend.sync_disconnect(true).await.unwrap_err().message,
        "cleanup_pending"
    );
    let retry = device.reopen().await;
    let status = retry.sync_status().unwrap();
    assert_eq!(status.mode, SyncMode::Disabled);
    assert!(status.device_id.is_none());
    assert_eq!(status.warning_code.as_deref(), Some("cleanup_pending"));
    use crate::sync::workflow::Command;
    let blocked = Command::Devices.run(&retry).await;
    assert!(matches!(blocked, Err(e) if e.message == "cleanup_pending"));
    assert!(retry
        .sync_configure_custom_webdav(
            dav.url.clone(),
            "u".into(),
            "p".into(),
            [SyncScope::Core].into()
        )
        .await
        .is_err());
    Command::Disconnect.run(&retry).await.unwrap();
    assert!(!device
        .credentials
        .secrets
        .lock()
        .contains_key("sync.dav_password"));
    for b in [&stale, backend, &retry] {
        b.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn switching_from_pairing_to_recovery_locks_the_existing_seed_on_restart() {
    let dav = Dav::start().await;
    let a = Device::new().await;
    let b = Device::new().await;
    configure(&a.backend, &dav).await;
    configure(&b.backend, &dav).await;
    let created = a.backend.sync_create_vault(None).await.unwrap();
    let status = &created.status;
    b.backend
        .sync_pairing_request(
            status.vault_address.clone().unwrap(),
            status.remote_pin.clone().unwrap(),
        )
        .await
        .unwrap();
    let pass = "pairing-recovery-passphrase";
    b.backend
        .sync_recover_with_phrase(created.recovery_phrase.clone(), None, Some(pass.into()))
        .await
        .unwrap();
    b.backend.shutdown().await.unwrap();
    let reopened = b.reopen().await;
    assert_eq!(reopened.sync_status().unwrap().state, SyncState::Locked);
    assert!(reopened.sync_now().await.is_err());
    assert_eq!(
        reopened.sync_unlock(pass.into()).await.unwrap().state,
        SyncState::Ready
    );
    reopened.shutdown().await.unwrap();
    a.backend.shutdown().await.unwrap();
}

async fn official_device() -> Device {
    let device = Device::new().await;
    device.credentials.secrets.lock().insert(
        MARKETPLACE_GITHUB_TOKEN_ACCOUNT.into(),
        SecretValue::new("fixture-github"),
    );
    device
        .backend
        .sync_configure_official([SyncScope::Core].into())
        .await
        .unwrap();
    let created = device.backend.sync_create_vault(None).await.unwrap();
    assert_eq!(created.status.state, SyncState::Ready);
    device
}

pub(super) fn expire_session(device: &Device) {
    let mut secrets = device.credentials.secrets.lock();
    let mut raw: serde_json::Value =
        serde_json::from_str(secrets["sync.session_token"].expose_secret()).unwrap();
    raw["expiresAt"] = json!(1);
    secrets.insert(
        "sync.session_token".into(),
        SecretValue::new(raw.to_string()),
    );
}

#[tokio::test]
async fn expired_official_session_renews_and_persists_without_another_device_flow() {
    use std::sync::atomic::Ordering;
    let server = Dav::start().await;
    let origin = server.url.trim_end_matches("/fixture/").to_owned();
    TEST_BROKER_ORIGIN
        .scope(origin, async {
            let device = official_device().await;
            expire_session(&device);
            let status = device.backend.sync_now().await.unwrap();
            assert_eq!(status.state, SyncState::Ready);
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 2);
            assert!(device.credentials.secrets.lock()["sync.session_token"]
                .expose_secret()
                .contains("fixture-ticket-2"));
            device.backend.shutdown().await.unwrap();
            let reopened = device.reopen().await;
            assert_eq!(
                reopened.sync_now().await.unwrap().device_id,
                status.device_id
            );
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 2);
            reopened.shutdown().await.unwrap();
        })
        .await;
}

#[tokio::test]
async fn official_dav_401_retries_conditional_edit_once_and_limits_repeated_denial() {
    use std::sync::atomic::Ordering;
    let server = Dav::start().await;
    let origin = server.url.trim_end_matches("/fixture/").to_owned();
    TEST_BROKER_ORIGIN
        .scope(origin, async {
            let device = official_device().await;
            let backend = &device.backend;
            server.broker.deny_through.store(1, Ordering::Release);
            backend.add_vocabulary("renewed-edit".into(), None).unwrap();
            let status = backend.sync_now().await.unwrap();
            assert_eq!(status.pending_changes, 0);
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 2);
            server
                .broker
                .deny_through
                .store(usize::MAX, Ordering::Release);
            assert_eq!(
                backend.sync_now().await.unwrap_err().message,
                "dav_access_denied"
            );
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 3);
            server.broker.reject_github.store(true, Ordering::Release);
            assert_eq!(
                backend.sync_now().await.unwrap_err().message,
                "sign_in_required"
            );
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 3);
            backend.shutdown().await.unwrap();
        })
        .await;
}

#[tokio::test]
async fn both_expiry_and_401_reject_another_tenant_before_any_dav_request_or_token_save() {
    use std::sync::atomic::Ordering;
    let server = Dav::start().await;
    let origin = server.url.trim_end_matches("/fixture/").to_owned();
    TEST_BROKER_ORIGIN
        .scope(origin, async {
            let device = official_device().await;
            server.broker.deny_through.store(1, Ordering::Release);
            server.broker.wrong_tenant.store(true, Ordering::Release);
            for expire in [false, true] {
                if expire {
                    expire_session(&device);
                }
                let original = device.credentials.secrets.lock()["sync.session_token"].clone();
                let failure = device.backend.sync_now().await.unwrap_err();
                assert_eq!(failure.message, "account_changed");
                assert_eq!(
                    device.credentials.secrets.lock()["sync.session_token"],
                    original
                );
                assert!(server.revoked.load(Ordering::Acquire));
            }
            assert_eq!(server.broker.grants.load(Ordering::Acquire), 3);
            device.backend.shutdown().await.unwrap();
        })
        .await;
}

#[tokio::test]
async fn missing_session_reauthorizes_before_binding_and_requires_recovery_after() {
    let server = Dav::start().await;
    let origin = server.url.trim_end_matches("/fixture/").to_owned();
    TEST_BROKER_ORIGIN
        .scope(origin, async {
            let device = Device::new().await;
            device.credentials.secrets.lock().insert(
                MARKETPLACE_GITHUB_TOKEN_ACCOUNT.into(),
                SecretValue::new("fixture-github"),
            );
            device
                .backend
                .sync_configure_official([SyncScope::Core].into())
                .await
                .unwrap();
            device
                .credentials
                .secrets
                .lock()
                .remove("sync.session_token");
            let reauthed = device
                .backend
                .sync_configure_official([SyncScope::Core].into())
                .await
                .unwrap();
            assert_eq!(reauthed.mode, SyncMode::OfficialWebDav);
            assert!(device
                .credentials
                .secrets
                .lock()
                .contains_key("sync.session_token"));

            device.backend.sync_create_vault(None).await.unwrap();
            device
                .credentials
                .secrets
                .lock()
                .remove("sync.session_token");
            let err = device
                .backend
                .sync_configure_official([SyncScope::Core].into())
                .await
                .unwrap_err();
            assert_eq!(err.message, "recovery_required");
            device.backend.shutdown().await.unwrap();
        })
        .await;
}

#[tokio::test]
async fn importing_settings_invalidates_both_whole_drafts_and_field_edits() {
    use crate::local_documents::{ConflictChoice, ConflictSide};
    use crate::local_migration_bundle::RestoreMode;
    use crate::{BackendErrorCode, NoopSettingsRuntime, SettingsUpdateOptions};
    let source = Device::new().await;
    let target = Device::new().await;
    let dst = &target.backend;
    let strict = SettingsUpdateOptions::STRICT;
    let (mut draft, revision) = dst.settings_snapshot();
    let original = draft.theme_mode;
    let mut change = source.backend.get_preferences();
    change.theme_mode = crate::shared_types::ThemeMode::Dark;
    assert_ne!(original, change.theme_mode);
    source
        .backend
        .update_settings(change, strict, &NoopSettingsRuntime)
        .unwrap();
    let bundle = source
        .backend
        .export_local_migration_bundle(Default::default())
        .await
        .unwrap();
    let preview = dst
        .preview_local_migration_bundle(&bundle.bytes, None, RestoreMode::Replace)
        .await
        .unwrap();
    let choices: Vec<_> = preview
        .conflicts
        .iter()
        .map(|c| ConflictChoice {
            conflict_id: c.conflict_id.clone(),
            side: ConflictSide::Remote,
        })
        .collect();
    dst.import_local_migration_bundle(
        &bundle.bytes,
        None,
        RestoreMode::Replace,
        &choices,
        Some(preview.observed_generation),
        preview.observed_android_revision,
    )
    .await
    .unwrap();
    let (restored, after) = dst.settings_snapshot();
    assert_eq!(restored.theme_mode, crate::shared_types::ThemeMode::Dark);
    draft.microphone_device_name = "new input".into();
    assert!(after > revision);
    let edits = crate::settings::patch::PreferencePatch::from([(
        "/themeMode".into(),
        serde_json::json!(original),
    )]);
    let stale = strict.at_revision(revision);
    assert_eq!(
        dst.commit_preference_patch(&edits, stale, &NoopSettingsRuntime)
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(
        dst.update_settings(draft, stale, &NoopSettingsRuntime)
            .unwrap_err()
            .code,
        BackendErrorCode::Busy
    );
    assert_eq!(dst.settings_snapshot(), (restored, after));
}
