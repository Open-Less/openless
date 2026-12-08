//! The three production adapter modules, with only OS path discovery injected.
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
#[path = "../../../../src-tauri/src/persistence/preferences.rs"]
mod app;
#[allow(dead_code)]
#[path = "../../../../../macos/src-tauri/src/persistence/preferences.rs"]
mod macos;
#[allow(dead_code)]
#[path = "../../../../../windows/src-tauri/src/persistence/preferences.rs"]
mod windows;

trait Adapter {
    fn core(&self) -> Arc<openless_core::PreferencesStore>;
    fn get(&self) -> openless_core::UserPreferences;
    fn set(&self, value: openless_core::UserPreferences);
}
macro_rules! adapter {
    ($module:ident) => {
        impl Adapter for $module::PreferencesStore {
            fn core(&self) -> Arc<openless_core::PreferencesStore> {
                self.core()
            }
            fn get(&self) -> openless_core::UserPreferences {
                self.get()
            }
            fn set(&self, value: openless_core::UserPreferences) {
                self.set(value).unwrap();
            }
        }
    };
}
adapter!(app);
adapter!(macos);
adapter!(windows);
fn open(kind: usize, root: &Path) -> Box<dyn Adapter> {
    DIRECTORY.with(|path| *path.borrow_mut() = root.to_path_buf());
    match kind {
        0 => Box::new(app::PreferencesStore::new().unwrap()),
        1 => Box::new(macos::PreferencesStore::new().unwrap()),
        _ => Box::new(windows::PreferencesStore::new().unwrap()),
    }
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
    let profile = crate::build_identity::platform_profile();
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
    for kind in 0..3 {
        for seed in ["fresh", "legacy", "split"] {
            let server = Server::new().await;
            let source_root = std::env::temp_dir()
                .join(format!("desktop-sqlite-source-{}", uuid::Uuid::new_v4()));
            let source_adapter = open(kind, &source_root);
            let source = backend(&server, &source_root, source_adapter.core()).await;
            let mut remote = source_adapter.get();
            remote.show_capsule = false;
            source_adapter.set(remote);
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
                    &crate::build_identity::platform_profile(),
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
            let wrapper = open(kind, &root);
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
            wrapper.set(edited);
            assert!(!wrapper.get().show_capsule);
            drop(target);
            drop(wrapper);
            let restarted = open(kind, &root);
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
            let wrapper = open(0, &root);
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
            let wrapper = open(0, &root);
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
