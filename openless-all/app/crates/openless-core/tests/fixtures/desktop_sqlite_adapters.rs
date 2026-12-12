//! The shared production adapter with per-test path and platform discovery.
use super::*;
use std::path::Path;
thread_local! { static DIRECTORY: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) }; }
fn data_dir() -> anyhow::Result<PathBuf> {
    Ok(DIRECTORY.with(|path| path.borrow().clone()))
}
fn ensure_dir(path: &Path) -> anyhow::Result<()> {
    Ok(std::fs::create_dir_all(path)?)
}

#[allow(dead_code)]
#[path = "../../../openless-tauri-shared/src/persistence/preferences.rs"]
mod shared;

thread_local! {
    static PROFILE: std::cell::RefCell<openless_core::PlatformProfile> =
        std::cell::RefCell::new(openless_core::PlatformProfile::portable());
}

pub(crate) struct TestPaths;

pub(crate) fn persistence_paths() -> TestPaths {
    TestPaths
}

impl TestPaths {
    pub(crate) fn platform_profile(&self) -> openless_core::PlatformProfile {
        PROFILE.with(|profile| profile.borrow().clone())
    }
}

fn open(profile: &openless_core::PlatformProfile, root: &Path) -> shared::PreferencesStore {
    DIRECTORY.with(|path| *path.borrow_mut() = root.to_path_buf());
    PROFILE.with(|current| *current.borrow_mut() = profile.clone());
    shared::PreferencesStore::new().unwrap()
}

async fn backend(
    server: &Server,
    root: &Path,
    preferences: Arc<openless_core::PreferencesStore>,
) -> OpenLessBackend {
    let credentials = Arc::new(InMemoryCredentialStore::default());
    credentials
        .write(
            CredentialKey::new(
                CredentialNamespace::Marketplace,
                None,
                MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
            )
            .unwrap(),
            SecretValue::new("cloud-fixture-token"),
        )
        .await
        .unwrap();
    let profile = persistence_paths().platform_profile();
    let mut repositories =
        openless_core::BackendRepositories::open_with_profile(root, &profile).unwrap();
    repositories.preferences = preferences;
    let mut dependencies = BackendDependencies::unsupported();
    dependencies.credential_store = credentials;
    dependencies.marketplace_config = Some(MarketplaceConfig::new(&server.url).unwrap());
    OpenLessBackend::new_with_repositories(
        BackendConfig {
            data_dir: root.to_path_buf(),
            ..BackendConfig::for_profile(profile)
        },
        dependencies,
        repositories,
    )
    .unwrap()
}

#[tokio::test]
async fn real_desktop_constructors_restore_edit_and_restart_share_one_database() {
    for profile in [
        openless_core::PlatformProfile::portable(),
        openless_core::PlatformProfile::macos(false),
        openless_core::PlatformProfile::windows(),
    ] {
        for seed in ["fresh", "legacy", "split"] {
            let server = Server::new().await;
            let source_root = std::env::temp_dir()
                .join(format!("desktop-sqlite-source-{}", uuid::Uuid::new_v4()));
            let source_adapter = open(&profile, &source_root);
            let source = backend(&server, &source_root, source_adapter.core()).await;
            let mut remote = source_adapter.get();
            remote.show_capsule = false;
            source_adapter.set(remote).unwrap();
            source
                .cloud_sync_upload(0, CloudSyncUiPreferences::default())
                .await
                .unwrap();
            let root = std::env::temp_dir()
                .join(format!("desktop-sqlite-{seed}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&root).unwrap();
            if seed != "fresh" {
                std::fs::write(root.join("preferences.json"), br#"{"showCapsule":true,"streamingInsertDefaultMigrated":true,"futureUnknown":{"n":42}}"#).unwrap();
            }
            if seed == "split" {
                let old = openless_core::PreferencesStore::open_with_profile(
                    root.join("preferences.json"),
                    &persistence_paths().platform_profile(),
                )
                .unwrap();
                let mut value = old.get();
                value.microphone_device_name = "file-scoped newer edit".into();
                old.set(value).unwrap();
                drop(old);
                // Shared row repositories may already exist, with no preferences row.
                let dictionary = openless_core::DictionaryStore::at_data_dir(&root);
                dictionary.add("keep shared rows".into(), None).unwrap();
                drop(dictionary);
            }
            let wrapper = open(&profile, &root);
            assert!(wrapper.get().show_capsule);
            if seed == "split" {
                assert_eq!(
                    wrapper.get().microphone_device_name,
                    "file-scoped newer edit"
                );
            }
            let target = backend(&server, &root, wrapper.core()).await;
            target.cloud_sync_restore().await.unwrap();
            assert!(!wrapper.get().show_capsule);
            let mut edited = wrapper.get();
            edited.microphone_device_name = "after restore".into();
            wrapper.set(edited).unwrap();
            assert!(!wrapper.get().show_capsule);
            drop(target);
            drop(wrapper);
            let restarted = open(&profile, &root);
            assert!(!restarted.get().show_capsule);
            assert_eq!(restarted.get().microphone_device_name, "after restore");
            if seed != "fresh" {
                let payload =
                    openless_core::store::debug_document_bytes(&root, "preferences.json").unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&payload).unwrap()["futureUnknown"]["n"],
                    42
                );
            }
            assert!(!root.join("preferences.json.sqlite3").exists());
            if seed == "split" {
                assert!(root
                    .join("preferences.json.sqlite3.consolidated.bak")
                    .exists());
            }
            drop(restarted);
            drop(source);
            drop(source_adapter);
            std::fs::remove_dir_all(root).unwrap();
            std::fs::remove_dir_all(source_root).unwrap();
        }
    }
}

#[tokio::test]
async fn legacy_upload_cannot_publish_recovered_old_or_empty_data() {
    for with_backup in [false, true] {
        let server = Server::new().await;
        let root = std::env::temp_dir().join(format!("desktop-corrupt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        if with_backup {
            std::fs::write(
                root.join("dictionary.json"),
                br#"[{"id":"old","phrase":"old"}]"#,
            )
            .unwrap();
        }
        {
            let wrapper = open(&openless_core::PlatformProfile::portable(), &root);
            let device = backend(&server, &root, wrapper.core()).await;
            device
                .add_vocabulary("newer SQL-only value".into(), None)
                .unwrap();
            if with_backup {
                device.remove_vocabulary("old").unwrap();
            }
            device
                .cloud_sync_upload(0, CloudSyncUiPreferences::default())
                .await
                .unwrap();
        }
        let before = server.state.lock().unwrap().requests.len();
        std::fs::write(
            openless_core::store::database_path(&root),
            b"injected damage",
        )
        .unwrap();
        {
            let wrapper = open(&openless_core::PlatformProfile::portable(), &root);
            let device = backend(&server, &root, wrapper.core()).await;
            assert!(device
                .cloud_sync_upload(1, CloudSyncUiPreferences::default())
                .await
                .is_err());
            assert_eq!(server.state.lock().unwrap().requests.len(), before);
            assert!(
                openless_core::store::recovery_status(&root)
                    .unwrap()
                    .unwrap()
                    .sync_blocked
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
