#![cfg(test)]
mod limited_tests;
#[cfg(test)]
mod __runtime_seam_test_marker {}

mod local_compatibility;

use super::*;
use crate::credentials::{CredentialKey, SecretValue, SyncCredentials};
use crate::host_profiles::HostProfiles;
use crate::local_documents::*;
use crate::local_documents::{
    crypto::DerivedKey,
    format::{DocumentKind, LogicalDocument},
};
use crate::{BackendError, BackendErrorCode};
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use zeroize::Zeroizing;

/// Documents migrated into the SQLite store; everything else stays a real file.
const STORE_DOCUMENTS: &[&str] = &[
    "preferences.json",
    "style-packs.json",
    "activity.json",
    "dictionary.json",
    "correction-rules.json",
    "vocab-presets.json",
    "active-vocab-group.json",
    "app-style-routing.json",
    "expression-profile.json",
    "input-app-catalog-cache.json",
];

fn document_name(path: &std::path::Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    STORE_DOCUMENTS.contains(&name.as_str()).then_some(name)
}

/// Reads a store document payload, falling back to a real file.
fn disk_document(path: &std::path::Path) -> Vec<u8> {
    match document_name(path) {
        Some(name) if !path.exists() => {
            crate::store::debug_document_bytes(path.parent().unwrap(), &name).unwrap_or_default()
        }
        _ => crate::fs_ops::read(path).unwrap(),
    }
}

/// Writes a store document payload (simulating an external edit) or a real file.
fn write_document(path: &std::path::Path, bytes: &[u8]) {
    match document_name(path) {
        Some(name) => {
            crate::store::debug_write_document(path.parent().unwrap(), &name, bytes).unwrap()
        }
        None => crate::fs_ops::write(path, bytes).unwrap(),
    }
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("openless-sync-store-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = crate::fs_ops::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
struct TestCredentials {
    value: Arc<Mutex<SyncCredentials>>,
    failures: Arc<Mutex<VecDeque<bool>>>,
    read_barrier: Arc<Mutex<Option<Arc<tokio::sync::Barrier>>>>,
    bound_gate: Arc<Mutex<Option<Arc<SyncWriteGate>>>>,
}
fn unsupported<T: Send + 'static>() -> BoxFuture<'static, Result<T, BackendError>> {
    Box::pin(async {
        Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "fixture unused",
        ))
    })
}
impl CredentialStore for TestCredentials {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        let mut bound = self.bound_gate.lock().unwrap();
        if bound
            .as_ref()
            .is_some_and(|existing| !Arc::ptr_eq(existing, &gate))
        {
            return Err(BackendError::new(
                BackendErrorCode::InvalidState,
                "different sync gate",
            ));
        }
        *bound = Some(gate);
        Ok(())
    }
    fn status(
        &self,
        _: crate::shared_types::UserPreferences,
    ) -> BoxFuture<'static, Result<crate::shared_types::CredentialsStatus, BackendError>> {
        unsupported()
    }
    fn read(
        &self,
        _: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        unsupported()
    }
    fn write(
        &self,
        _: CredentialKey,
        _: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported()
    }
    fn remove(&self, _: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported()
    }
    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            if this.bound_gate.lock().unwrap().is_none() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "unbound sync gate",
                ));
            }
            let value = this.value.lock().unwrap().clone();
            let barrier = this.read_barrier.lock().unwrap().clone();
            if let Some(barrier) = barrier {
                barrier.wait().await;
                barrier.wait().await;
            }
            Ok(value)
        })
    }
    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let valid = self
            .bound_gate
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|gate| permit.belongs_to(gate));
        let value = self.value.lock().unwrap().clone();
        Box::pin(async move {
            if !valid {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "unbound sync gate",
                ));
            }
            Ok(value)
        })
    }
    fn replace_sync_credentials(
        &self,
        value: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let valid = self
            .bound_gate
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|gate| permit.belongs_to(gate));
        let this = self.clone();
        Box::pin(async move {
            if !valid {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "unbound sync gate",
                ));
            }
            if this.failures.lock().unwrap().pop_front().unwrap_or(false) {
                return Err(BackendError::new(
                    BackendErrorCode::Persistence,
                    "fixture credential failure",
                ));
            }
            *this.value.lock().unwrap() = value;
            Ok(())
        })
    }
}
struct Extensions {
    values: Mutex<BTreeMap<String, SecretJson>>,
    protector: Arc<dyn JournalProtector>,
    key_requested: AtomicBool,
    ui_revision: Mutex<Option<String>>,
}
impl ProtectedExtensionStore for Extensions {
    fn read_scope(&self, scope: SyncScope) -> BoxFuture<'_, DocumentResult<Option<SecretJson>>> {
        Box::pin(async move {
            Ok(self
                .values
                .lock()
                .unwrap()
                .get(&state::scope_id(&scope)?)
                .cloned())
        })
    }
    fn write_scope(
        &self,
        scope: SyncScope,
        value: SecretJson,
    ) -> BoxFuture<'_, DocumentResult<()>> {
        Box::pin(async move {
            self.values
                .lock()
                .unwrap()
                .insert(state::scope_id(&scope)?, value);
            Ok(())
        })
    }
    fn read_device(
        &self,
        key: DeviceExtensionKey,
    ) -> BoxFuture<'_, DocumentResult<Option<SecretJson>>> {
        Box::pin(async move { Ok(self.values.lock().unwrap().get(key.storage_name()).cloned()) })
    }
    fn write_device(
        &self,
        key: DeviceExtensionKey,
        value: SecretJson,
    ) -> BoxFuture<'_, DocumentResult<()>> {
        Box::pin(async move {
            self.values
                .lock()
                .unwrap()
                .insert(key.storage_name().into(), value);
            if key == DeviceExtensionKey::UiPreferences {
                *self.ui_revision.lock().unwrap() = Some(uuid::Uuid::new_v4().to_string());
            }
            Ok(())
        })
    }
    fn read_ui_revision(&self) -> BoxFuture<'_, DocumentResult<Option<String>>> {
        Box::pin(async move { Ok(self.ui_revision.lock().unwrap().clone()) })
    }
    fn journal_protector(&self) -> BoxFuture<'_, DocumentResult<Arc<dyn JournalProtector>>> {
        Box::pin(async move {
            self.key_requested.store(true, Ordering::Release);
            Ok(Arc::clone(&self.protector))
        })
    }
}
#[derive(Clone, Default)]
struct TestEffects {
    targets: Arc<Mutex<Vec<crate::shared_types::UserPreferences>>>,
    failures: Arc<Mutex<VecDeque<bool>>>,
    wait: Arc<Mutex<Option<Arc<tokio::sync::Barrier>>>>,
    gate: Arc<Mutex<Option<std::sync::Weak<SyncWriteGate>>>>,
}
impl crate::config::RestoreRuntimeEffects for TestEffects {
    fn apply_target(
        &self,
        target: crate::shared_types::UserPreferences,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let this = self.clone();
        Box::pin(async move {
            let gate = this
                .gate
                .lock()
                .unwrap()
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .unwrap();
            assert!(
                gate.try_exclusive().is_err(),
                "effects must remain inside the exclusive restore fence"
            );
            assert!(
                gate.begin_mutation().is_err(),
                "ordinary writes must remain blocked during effects"
            );
            this.targets.lock().unwrap().push(target);
            let barrier = this.wait.lock().unwrap().clone();
            if let Some(barrier) = barrier {
                barrier.wait().await;
                barrier.wait().await;
            }
            if this.failures.lock().unwrap().pop_front().unwrap_or(false) {
                Err(BackendError::new(
                    BackendErrorCode::Platform,
                    "fixture effects failure",
                ))
            } else {
                Ok(())
            }
        })
    }
}

struct Fixture {
    _temp: Temp,
    store: CoreSyncStore,
    repo: BackendRepositories,
    credentials: TestCredentials,
    extensions: Arc<Extensions>,
    scope: SyncScope,
    effects: TestEffects,
}
#[tokio::test]
async fn sqlite_recovery_guard_blocks_readonly_and_locked_exports_before_tombstones() {
    let fixture = Fixture::new();
    let before = fixture.extensions.values.lock().unwrap().clone();
    crate::fs_ops::write(
        fixture._temp.0.join("openless.sqlite3.recovered"),
        "injected-lossy-recovery",
    )
    .unwrap();
    assert!(fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .is_err());
    let permit = fixture.store.inner.gate.try_exclusive().unwrap();
    assert!(fixture
        .store
        .capture_locked(&fixture.scope, &permit)
        .await
        .is_err());
    assert_eq!(*fixture.extensions.values.lock().unwrap(), before);
}

impl Fixture {
    fn new() -> Self {
        Self::with_profile(HostProfiles::linux(), "fixture-device", "macos")
    }

    fn with_profile(profile: crate::PlatformProfile, device_id: &str, os: &str) -> Self {
        let temp = Temp::new();
        let gate = gate::open_for_data_dir(&temp.0).unwrap();
        let repo = BackendRepositories::open(&temp.0, &profile).unwrap();
        let credentials = TestCredentials {
            value: Arc::new(Mutex::new(SyncCredentials {
                channels: vec![],
                credentials: vec![],
            })),
            failures: Arc::new(Mutex::new(VecDeque::new())),
            read_barrier: Arc::new(Mutex::new(None)),
            bound_gate: Arc::new(Mutex::new(None)),
        };
        let extensions = Arc::new(Extensions {
            values: Mutex::new(BTreeMap::from([(
                "sync-ui-preferences".into(),
                ui_preferences("en", "medium"),
            )])),
            protector: Arc::new(CryptoJournalProtector::new(Arc::new(
                DerivedKey::from_secret_bytes(Zeroizing::new([37; 32])),
            ))),
            key_requested: AtomicBool::new(false),
            ui_revision: Mutex::new(Some(uuid::Uuid::new_v4().to_string())),
        });
        let device = SourceDevice {
            id: device_id.into(),
            os: os.into(),
            arch: "aarch64".into(),
            app_version: "2.0.0-Beta.3".into(),
        };
        let scope = SyncScope {
            service_origin: "https://sync.example.test".into(),
            owner_github_id: "42".into(),
            vault_id: uuid::Uuid::new_v4().to_string(),
            key_id: uuid::Uuid::new_v4().to_string(),
            device_id: device.id.clone(),
        };
        let store = CoreSyncStore::new(
            repo.clone(),
            Arc::new(credentials.clone()),
            temp.0.clone(),
            device,
            gate,
            extensions.clone(),
            Arc::new(crate::TokioTaskSpawner),
        )
        .unwrap();
        store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
        let effects = TestEffects::default();
        *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
        store
            .bind_runtime_effects(Arc::new(effects.clone()))
            .unwrap();
        Self {
            _temp: temp,
            store,
            repo,
            credentials,
            extensions,
            scope,
            effects,
        }
    }
    fn reopened(self) -> Self {
        let profile = self.repo.preferences.platform_profile().clone();
        self.reopened_with_profile(profile)
    }

    fn reopened_with_profile(self, profile: crate::PlatformProfile) -> Self {
        let Self {
            _temp,
            store,
            repo,
            credentials,
            extensions,
            scope,
            effects,
        } = self;
        let device = store.device();
        let android = store.inner.android_migration.get().cloned();
        drop(store);
        drop(repo);
        credentials.bound_gate.lock().unwrap().take();
        let gate = gate::open_for_data_dir(&_temp.0).unwrap();
        let repo = BackendRepositories::open(&_temp.0, &profile).unwrap();
        let store = CoreSyncStore::new(
            repo.clone(),
            Arc::new(credentials.clone()),
            _temp.0.clone(),
            device,
            gate,
            extensions.clone(),
            Arc::new(crate::TokioTaskSpawner),
        )
        .unwrap();
        store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
        *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
        if let Some(android) = android {
            store.bind_android_migration_state(android).unwrap();
        }
        store
            .bind_runtime_effects(Arc::new(effects.clone()))
            .unwrap();
        Self {
            _temp,
            store,
            repo,
            credentials,
            extensions,
            scope,
            effects,
        }
    }

    async fn export(&self) -> ExportedDocuments {
        self.store.export_scope(self.scope.clone()).await.unwrap()
    }

    fn disk_preferences(&self) -> Value {
        let bytes = disk_document(&self._temp.0.join("preferences.json"));
        serde_json::from_slice(&bytes).unwrap()
    }

    fn context(&self, export: &ExportedDocuments) -> RestoreContext {
        RestoreContext {
            scope: self.scope.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            observed_revision: Revision::new(3),
            local_generation: export.generation,
            target_device: self.store.device(),
        }
    }
}
fn set_doc(set: &mut DocumentSet, kind: DocumentKind, id: &str, value: Value) {
    if let Some(old) = set
        .documents
        .iter_mut()
        .find(|doc| doc.kind == kind && doc.id == id)
    {
        old.value = value;
    } else {
        set.documents.push(LogicalDocument {
            id: id.into(),
            kind,
            schema_version: 1,
            value,
        });
    }
}
fn validate(set: DocumentSet) -> ValidatedSyncDocuments {
    validate_sync_documents(set, Revision::new(3)).unwrap()
}

#[tokio::test]
async fn restore_ignores_retired_reference_shortcut_on_the_receiving_device() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    let device = fixture.store.device();
    let profile = desired
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == device.id)
        .unwrap();
    profile.value["preferences"]["dictationReferenceKey"] = json!({"obsolete": true});
    let restored = fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    let receiver = restored
        .documents
        .documents()
        .documents
        .iter()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == device.id)
        .unwrap();
    assert!(receiver.value["preferences"]
        .get("dictationReferenceKey")
        .is_none());
}

#[tokio::test]
async fn personal_bundle_keeps_receiver_device_profile() {
    let fixture = Fixture::new();
    let captured = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let current = captured.documents;
    let artifact = export_validated_bundle(
        &current,
        BundleExportOptions {
            mode: crate::local_migration_bundle::BundleMode::PersonalMigration,
            credential_policy: crate::local_migration_bundle::CredentialPolicy::PasswordEncrypted,
            password: Some(BundlePassword::new("test-password").unwrap()),
            app_version: "test".into(),
            portable_android_preferences: None,
        },
    )
    .unwrap();
    let decoded = decode_bundle(
        &artifact.bytes,
        Some(&BundlePassword::new("test-password").unwrap()),
        captured.generation,
    )
    .unwrap();
    let prepared = fixture
        .store
        .prepare_bundle_documents(&current, decoded)
        .unwrap();
    assert!(prepared
        .documents()
        .documents
        .iter()
        .any(|document| document.kind == DocumentKind::DeviceProfile
            && document.id == current.documents().source_device.id));
}

#[tokio::test]
async fn local_bundle_restore_uses_document_revision_not_gate_generation() {
    let fixture = Fixture::new();
    fixture
        .store
        .set_ui_preferences(SecretJson::new(json!({
            "locale": "zh-CN",
            "fontScale": "medium",
        })))
        .await
        .unwrap();
    let artifact = fixture
        .store
        .export_local_bundle(BundleExportOptions::default())
        .await
        .unwrap();
    let generation = fixture.store.generation().unwrap();
    assert!(generation > Revision::new(0));

    fixture
        .store
        .import_local_bundle(
            &artifact.bytes,
            None,
            RestoreMode::Replace,
            &[],
            Some(generation),
            None,
        )
        .await
        .expect("a local bundle captured at the current generation should restore");
}

#[tokio::test]
async fn disabled_fresh_start_never_requests_local_key() {
    let fixture = Fixture::new();
    assert!(!fixture.extensions.key_requested.load(Ordering::Acquire));
}

#[tokio::test]
async fn capsule_display_native_restore_keeps_v2_through_legacy_edits_and_missing_fields() {
    for mode in [
        "cursorScreen",
        "primaryScreen",
        "foregroundWindowScreen",
        "allScreens",
    ] {
        let fixture = Fixture::new();
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut desired = before.documents.documents().clone();
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            "capsuleDisplayModeV2",
            json!(mode),
        );
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            "capsuleDisplayMode",
            json!("allScreens"),
        );
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap();
        let prefs = fixture.repo.preferences.get();
        assert_eq!(
            serde_json::to_value(&prefs).unwrap()["capsuleDisplayMode"],
            mode
        );
        assert_eq!(
            prefs.capsule_display_mode_v2,
            Some(prefs.capsule_display_mode)
        );

        let persisted: Value =
            serde_json::from_slice(&disk_document(&fixture._temp.0.join("preferences.json")))
                .unwrap();
        assert_eq!(persisted["capsuleDisplayMode"], mode);
        assert_eq!(persisted["capsuleDisplayModeV2"], mode);

        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut legacy = before.documents.documents().clone();
        legacy
            .documents
            .retain(|doc| doc.id != "capsuleDisplayModeV2");
        set_doc(
            &mut legacy,
            DocumentKind::Preferences,
            "capsuleDisplayMode",
            json!("cursorScreen"),
        );
        fixture
            .store
            .restore_scope(validate(legacy), fixture.context(&before))
            .await
            .unwrap();
        let prefs = fixture.repo.preferences.get();
        assert_eq!(
            serde_json::to_value(&prefs).unwrap()["capsuleDisplayMode"],
            mode
        );
        assert_eq!(
            prefs.capsule_display_mode_v2,
            Some(prefs.capsule_display_mode)
        );
    }
}

#[tokio::test]
async fn capsule_display_upgrade_does_not_overwrite_an_older_clients_retained_v2() {
    let fixture = Fixture::new();
    let mut state = state::ScopeState::empty(&fixture.scope).unwrap();
    state.retained_documents.push(LogicalDocument {
        id: "capsuleDisplayModeV2".into(),
        kind: DocumentKind::Preferences,
        schema_version: 1,
        value: json!("primaryScreen"),
    });
    fixture
        .extensions
        .write_scope(fixture.scope.clone(), state.secret_json().unwrap())
        .await
        .unwrap();
    let exported = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture.repo.preferences.get().capsule_display_mode_v2,
        Some(crate::CapsuleDisplayMode::PrimaryScreen)
    );
    assert!(exported
        .documents
        .documents()
        .documents
        .iter()
        .any(|doc| doc.id == "capsuleDisplayModeV2" && doc.value == json!("primaryScreen")));
    assert_eq!(
        fixture.repo.preferences.get().capsule_display_mode,
        crate::CapsuleDisplayMode::PrimaryScreen
    );

    let next = crate::settings::patch::patch_preferences(
        &fixture.repo.preferences.get(),
        &BTreeMap::from([("/capsuleDisplayMode".into(), json!("cursorScreen"))]),
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    fixture.repo.preferences.set(next).unwrap();
    let exported = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(exported
        .documents
        .documents()
        .documents
        .iter()
        .any(|doc| doc.id == "capsuleDisplayModeV2" && doc.value == json!("cursorScreen")));
}

#[tokio::test]
async fn complete_native_restore_keeps_all_history_order_unknown_preferences_and_activity_provenance(
) {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "futureSetting",
        json!({"nested":[1,2,3]}),
    );
    set_doc(
        &mut desired,
        DocumentKind::UiPreferences,
        "locale",
        json!("zh-CN"),
    );
    for index in 0..205 {
        let id = format!("history-{index:03}");
        set_doc(
            &mut desired,
            DocumentKind::History,
            &id,
            json!({"id":id,"createdAt":"2026-09-26T00:00:00Z","source":"quick_note","rawTranscript":format!("fixture {index}"),"finalText":format!("fixture {index}"),"mode":"raw","insertStatus":"notRequested","hasAudioRecording":false,"sortIndex":204-index}),
        );
    }
    for (source, count) in [("fixture-device", 4), ("other-device", 7)] {
        set_doc(
            &mut desired,
            DocumentKind::Activity,
            &format!("{source}:2026-09-26"),
            json!({"sourceDeviceId":source,"date":"2026-09-26","count":count,"chars":10,"durationMs":20}),
        );
    }
    let expected = native::canonicalize_native_documents(validate(desired)).unwrap();
    let result = fixture
        .store
        .restore_scope(expected.clone(), fixture.context(&before))
        .await
        .unwrap();
    assert_eq!(
        result.documents.documents().documents,
        expected.documents().documents
    );
    assert_eq!(result.generation.get(), before.generation.get() + 1);
    let history = fixture.repo.history.list().unwrap();
    assert_eq!(history.len(), 205);
    assert_eq!(history[0].id, "history-204");
    assert_eq!(fixture.repo.activity.snapshot().unwrap()[0].count, 11);
    let raw: Value =
        serde_json::from_slice(&disk_document(&fixture._temp.0.join("preferences.json"))).unwrap();
    assert!(
        raw.get("futureSetting").is_none(),
        "unknown remote preference stays in encrypted extension"
    );
    let again = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(again
        .documents
        .documents()
        .documents
        .iter()
        .any(|doc| doc.id == "futureSetting"));
    assert!(fixture
        .store
        .inner
        .gate
        .registered_recovery_scopes()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn real_files_roll_back_after_credential_failure_and_recover_if_rollback_also_fails() {
    for failures in [vec![true, false], vec![true, true, false]] {
        let fixture = Fixture::new();
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut desired = before.documents.documents().clone();
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            "themeMode",
            json!("dark"),
        );
        fixture
            .credentials
            .failures
            .lock()
            .unwrap()
            .extend(failures.clone());
        let result = fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await;
        assert_eq!(
            result.unwrap_err(),
            if failures.len() == 2 {
                DocumentError::RestoreRolledBack
            } else {
                DocumentError::RecoveryRequired
            }
        );
        if failures.len() == 3 {
            assert!(fixture.store.is_recovering());
            let journal = crate::fs_ops::read_dir(fixture._temp.0.join("encrypted-sync"))
                .unwrap()
                .filter_map(Result::ok)
                .find(|entry| entry.file_name().to_string_lossy().starts_with("restore-"))
                .unwrap();
            let bytes = crate::fs_ops::read(journal.path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("themeMode"));
            fixture.store.recover_registered().await.unwrap();
        }
        let after = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert_eq!(
            after.documents.documents().documents,
            before.documents.documents().documents
        );
        assert_eq!(after.generation, before.generation);
        assert!(!fixture.store.is_recovering());
    }
}

#[tokio::test]
async fn optimistic_capture_does_not_block_writes_and_discards_a_mixed_snapshot() {
    let fixture = Fixture::new();
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    *fixture.credentials.read_barrier.lock().unwrap() = Some(barrier.clone());
    let store = fixture.store.clone();
    let scope = fixture.scope.clone();
    let capture = tokio::spawn(async move { store.export_scope(scope).await });
    barrier.wait().await;
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = !prefs.show_capsule)
        .unwrap();
    barrier.wait().await;
    assert_eq!(
        capture.await.unwrap().unwrap_err(),
        DocumentError::SourceChanged
    );
}

#[test]
fn every_preference_save_preserves_top_level_and_nested_unknown_values() {
    let fixture = Fixture::new();
    let path = fixture._temp.0.join("preferences.json");
    let mut raw: Value = serde_json::to_value(fixture.repo.preferences.get()).unwrap();
    raw["futureSetting"] = json!({"x":9});
    raw["customStylePrompts"]["futureMode"] = json!("keep");
    write_document(&path, &serde_json::to_vec(&raw).unwrap());
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = !prefs.show_capsule)
        .unwrap();
    fixture
        .repo
        .preferences
        .set_preserving_current_style_preferences(fixture.repo.preferences.get())
        .unwrap();
    let saved: Value = serde_json::from_slice(&disk_document(&path)).unwrap();
    assert_eq!(saved["futureSetting"], raw["futureSetting"]);
    assert_eq!(saved["customStylePrompts"]["futureMode"], "keep");
}

#[test]
fn unknown_nested_rows_abort_ordinary_mutation_without_writing_or_dirty_generation() {
    let fixture = Fixture::new();
    let generation = fixture.store.generation().unwrap();
    // A payload written by a build that knows a nested field this one does not.
    let mut styles = serde_json::to_value(fixture.repo.style_packs.list().unwrap()).unwrap();
    styles[0]["examples"] = json!([{"input":"a","output":"b","future":{"x":1}}]);
    let injected = styles[0].to_string();
    let id = styles[0]["id"].as_str().unwrap().to_string();
    crate::store::debug_set_row_payload(&fixture._temp.0, "style_pack", &id, &injected);
    assert_eq!(
        fixture
            .repo
            .style_packs
            .set_enabled(&id, false)
            .unwrap_err()
            .code,
        BackendErrorCode::Unsupported
    );
    assert_eq!(
        crate::store::debug_row_payload(&fixture._temp.0, "style_pack", &id).as_deref(),
        Some(injected.as_str()),
        "an unreadable row must not be rewritten"
    );
    assert_eq!(fixture.store.generation().unwrap(), generation);
}

#[tokio::test]
async fn baseline_updates_do_not_erase_newer_local_edits_or_tombstones() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = !prefs.show_capsule)
        .unwrap();
    let current = fixture.repo.preferences.get().show_capsule;
    fixture
        .store
        .record_baseline(
            fixture.scope.clone(),
            before.documents.documents().clone(),
            Revision::new(3),
        )
        .await
        .unwrap();
    assert_eq!(fixture.repo.preferences.get().show_capsule, current);
    let after = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(after.generation > before.generation);
}

fn png() -> Vec<u8> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO3c3b0AAAAASUVORK5CYII=").unwrap()
}

#[test]
fn failed_style_save_never_changes_live_cache() {
    let fixture = Fixture::new();
    let before = fixture.repo.style_packs.get("builtin.light").unwrap();
    let mut next = before.clone();
    next.name = "new title".into();
    let generation = fixture.store.generation().unwrap();
    crate::store::fail_next_write(&fixture._temp.0.join("style-packs.json"), false);
    assert!(fixture.repo.style_packs.update(next).is_err());
    assert_eq!(
        fixture.repo.style_packs.get("builtin.light").unwrap(),
        before
    );
    assert_eq!(fixture.store.generation().unwrap(), generation);
    assert!(!fixture.store.is_recovering());
}

#[tokio::test]
async fn uncertain_style_icon_and_import_commits_keep_their_referenced_assets() {
    for import in [false, true] {
        let fixture = Fixture::new();
        let pack = fixture
            .repo
            .style_packs
            .update_icon("builtin.light", Some(&png()))
            .unwrap();
        let original = pack.icon_path.unwrap();
        let archive = fixture
            .repo
            .style_packs
            .export_zip_bytes("builtin.light")
            .unwrap();
        crate::store::fail_next_write(&fixture._temp.0.join("style-packs.json"), true);
        let error = if import {
            fixture
                .repo
                .style_packs
                .import_from_zip_bytes(&archive)
                .unwrap_err()
        } else {
            fixture
                .repo
                .style_packs
                .update_icon("builtin.light", Some(&png()))
                .unwrap_err()
        };
        assert_eq!(
            error.code,
            BackendErrorCode::OutcomeUnknown,
            "import={import} {error:?}"
        );
        assert!(fixture.store.is_recovering());
        fixture.store.recover_registered().await.unwrap();
        assert!(!fixture.store.is_recovering());
        // An uncertain outcome keeps the committed rows; recovery reloads them.
        let persisted = fixture.repo.style_packs.list().unwrap();
        for pack in &persisted {
            if let Some(path) = &pack.icon_path {
                assert!(std::path::Path::new(path).is_file());
            }
        }
        assert!(std::path::Path::new(&original).is_file());
        assert_eq!(
            persisted
                .iter()
                .any(|pack| pack.id.starts_with("imported.")),
            import,
            "the committed import must survive recovery"
        );
    }
}

#[tokio::test]
async fn runtime_probe_rejects_restore_before_any_file_changes() {
    let fixture = Fixture::new();
    *fixture.store.inner.runtime_idle.lock().unwrap() = Some(Arc::new(|| false));
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    let result = fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await;
    assert_eq!(result.unwrap_err(), DocumentError::RuntimeBusy);
    assert!(!fixture.store.is_recovering());
    assert_eq!(fixture.store.generation().unwrap(), before.generation);
    assert!(!fixture.extensions.key_requested.load(Ordering::Acquire));
}

#[tokio::test]
async fn activity_restore_beyond_rolling_retention_keeps_every_source_record() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    let first = jiff::civil::date(2020, 1, 1);
    for index in 0..733 {
        let date = (first + jiff::Span::new().days(index)).to_string();
        set_doc(
            &mut desired,
            DocumentKind::Activity,
            &format!("fixture-device:{date}"),
            json!({"sourceDeviceId":"fixture-device","date":date,"count":1,"chars":2,"durationMs":3}),
        );
    }
    fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    assert_eq!(fixture.repo.activity.snapshot().unwrap().len(), 733);
}

#[tokio::test]
async fn all_eleven_kinds_restore_stable_ids_credentials_icons_presets_and_foreign_profiles() {
    use base64::Engine;
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    set_doc(
        &mut desired,
        DocumentKind::UiPreferences,
        "locale",
        json!("ja"),
    );
    set_doc(
        &mut desired,
        DocumentKind::Channels,
        "llm:stable-llm",
        json!({"id":"stable-llm","namespace":"llm","providerType":"requesty","name":"Fixture API","enabled":true,"order":0,"active":true}),
    );
    set_doc(
        &mut desired,
        DocumentKind::ProviderCredentials,
        "llm:stable-llm",
        json!({"channelId":"stable-llm","namespace":"llm","accounts":{"ark.api_key":"fixture-private-key","ark.endpoint":"https://router.requesty.ai/v1","ark.model_id":"fixture-model"}}),
    );
    set_doc(
        &mut desired,
        DocumentKind::Dictionary,
        "stable-word",
        json!({"id":"stable-word","phrase":"OpenLess fixture","note":"fixture note","enabled":true,"hits":2,"createdAt":"2026-09-26T00:00:00Z","sortIndex":0}),
    );
    set_doc(
        &mut desired,
        DocumentKind::Corrections,
        "stable-rule",
        json!({"id":"stable-rule","pattern":"opnless","replacement":"OpenLess","enabled":true,"createdAt":"2026-09-26T00:00:00Z","source":"learned","sortIndex":0}),
    );
    set_doc(
        &mut desired,
        DocumentKind::VocabularyPresets,
        "custom:stable-preset",
        json!({"id":"stable-preset","origin":"custom","name":"Private words","phrases":["one","two"],"enabled":true,"order":0}),
    );
    let builtin = crate::vocabulary::builtin_vocab_presets()
        .into_iter()
        .next()
        .unwrap()
        .id;
    set_doc(
        &mut desired,
        DocumentKind::VocabularyPresets,
        &format!("override:{builtin}"),
        json!({"id":builtin,"origin":"override","name":"Override words","phrases":["three"],"enabled":true,"order":0}),
    );
    set_doc(
        &mut desired,
        DocumentKind::VocabularyPresets,
        "builtin:ai-research",
        json!({"id":"ai-research","origin":"builtin_state","name":null,"phrases":[],"enabled":false,"order":0}),
    );
    let icon = base64::engine::general_purpose::STANDARD.encode(png());
    let style = desired
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::StylePacks && doc.id == "builtin.light")
        .unwrap();
    style.value["icon"] = json!({"mime":"image/png","base64":icon});
    set_doc(
        &mut desired,
        DocumentKind::History,
        "stable-history",
        json!({"id":"stable-history","createdAt":"2026-09-26T00:00:00Z","source":"quick_note","rawTranscript":"Fixture note","finalText":"Fixture note","mode":"raw","insertStatus":"notRequested","hasAudioRecording":false,"sortIndex":0}),
    );
    set_doc(
        &mut desired,
        DocumentKind::Activity,
        "foreign-device:2026-09-26",
        json!({"sourceDeviceId":"foreign-device","date":"2026-09-26","count":2,"chars":4,"durationMs":8}),
    );
    set_doc(
        &mut desired,
        DocumentKind::DeviceProfile,
        "foreign-device",
        json!({"device":{"id":"foreign-device","os":"windows","arch":"x86_64","appVersion":"2.0.0-Beta.3"},"preferences":{"microphoneDeviceName":"foreign microphone","codingAgentExe":"C:\\fixture\\do-not-run.exe"},"channels":[{"id":"foreign-local","namespace":"asr","providerType":"foundry-local-whisper","name":"Foreign local model","enabled":true,"order":0,"active":true}],"providerCredentials":[{"channelId":"foreign-local","namespace":"asr","accounts":{"asr.model":"fixture-local-model"}}],"windowPositions":[]}),
    );
    let desired = native::canonicalize_native_documents(validate(desired)).unwrap();
    let result = fixture
        .store
        .restore_scope(desired.clone(), fixture.context(&before))
        .await
        .unwrap();
    assert_eq!(
        result.documents.documents().documents,
        desired.documents().documents
    );
    let kinds = result
        .documents
        .documents()
        .documents
        .iter()
        .map(|doc| doc.kind)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(kinds.len(), 11);
    {
        let credentials = fixture.credentials.value.lock().unwrap();
        assert_eq!(credentials.channels.len(), 1);
        assert_eq!(credentials.channels[0].id, "stable-llm");
        assert_eq!(
            credentials.credentials[0].accounts["ark.api_key"],
            "fixture-private-key"
        );
    }
    assert_ne!(
        fixture.repo.preferences.get().microphone_device_name,
        "foreign microphone"
    );
    assert_eq!(fixture.repo.vocabulary.list().unwrap()[0].id, "stable-word");
    assert_eq!(
        fixture.repo.correction_rules.list().unwrap()[0].id,
        "stable-rule"
    );
    let presets = crate::vocabulary::list_vocab_presets(&fixture._temp.0).unwrap();
    assert_eq!(presets.custom[0].id, "stable-preset");
    assert_eq!(presets.overrides[0].phrases, vec!["three"]);
    crate::vocabulary::set_active_vocab_group(&fixture._temp.0, Some("stable-preset")).unwrap();
    let after_switch = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert_eq!(
        after_switch.documents.documents().documents,
        result.documents.documents().documents
    );
    let group = &presets.custom[0];
    crate::vocabulary::write_vocab_group(
        &fixture._temp.0,
        Some(group.clone()),
        crate::VocabPreset {
            name: "教育".into(),
            phrases: vec!["张宇晨".into()],
            ..group.clone()
        },
    )
    .unwrap();
    let after_edit = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let exported = after_edit
        .documents
        .documents()
        .documents
        .iter()
        .find(|doc| doc.kind == DocumentKind::VocabularyPresets && doc.id == "custom:stable-preset")
        .unwrap();
    assert_eq!(exported.value["name"], "教育");
    assert_eq!(exported.value["phrases"], json!(["张宇晨"]));
    assert_eq!(
        fixture.repo.vocabulary.effective_phrases().unwrap(),
        vec!["张宇晨"]
    );
    assert!(fixture
        .repo
        .style_packs
        .icon_data_url("builtin.light")
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn deletion_ledger_and_upload_baseline_are_isolated_by_account_vault_scope() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Dictionary,
        "deleted-word",
        json!({"id":"deleted-word","phrase":"remove me","note":null,"enabled":true,"hits":0,"createdAt":"2026-09-26T00:00:00Z","sortIndex":0}),
    );
    let seeded = fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    fixture
        .store
        .record_baseline(
            fixture.scope.clone(),
            seeded.documents.documents().clone(),
            Revision::new(3),
        )
        .await
        .unwrap();
    fixture.repo.vocabulary.remove("deleted-word").unwrap();
    let deleted = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(deleted
        .documents
        .documents()
        .tombstones
        .iter()
        .any(|mark| mark.id == "deleted-word"));
    let mut other = fixture.scope.clone();
    other.owner_github_id = "43".into();
    other.vault_id = uuid::Uuid::new_v4().to_string();
    let fresh = fixture.store.export_scope(other).await.unwrap();
    assert!(fresh.documents.documents().tombstones.is_empty());
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = !prefs.show_capsule)
        .unwrap();
    fixture
        .store
        .record_baseline(
            fixture.scope.clone(),
            deleted.documents.documents().clone(),
            Revision::new(4),
        )
        .await
        .unwrap();
    let later = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(later
        .documents
        .documents()
        .tombstones
        .iter()
        .any(|mark| mark.id == "deleted-word"));
    assert!(later.generation > deleted.generation);
}

#[tokio::test]
async fn a_delayed_refresh_does_not_overwrite_the_committed_startup_cache() {
    use openless_application::desktop_files::InterfaceBoot;
    let fixture = Fixture::new();
    let old = fixture.extensions.read_ui_revision().await.unwrap();
    fixture
        .store
        .set_ui_preferences(ui_preferences("fr", "small"))
        .await
        .unwrap();
    let current = fixture.extensions.read_ui_revision().await.unwrap();
    assert_ne!(old, current);
    let boot = InterfaceBoot {
        locale: "fr".into(),
        scale: "small".into(),
    };
    fixture
        .store
        .cache_interface_if_current(boot.clone(), current)
        .await;
    fixture
        .store
        .cache_interface_if_current(InterfaceBoot::default(), old)
        .await;
    assert_eq!(
        InterfaceBoot::load(&fixture.store.inner.data_dir),
        Some(boot)
    );
}

#[tokio::test]
async fn ui_compare_and_swap_rejects_an_old_mirror_after_restore_and_preserves_generation() {
    let fixture = Fixture::new();
    let old = fixture.extensions.read_ui_revision().await.unwrap();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::UiPreferences,
        "locale",
        json!("ja"),
    );
    let restored = fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    let result = fixture
        .store
        .set_ui_preferences_checked(ui_preferences("en", "large"), old)
        .await;
    assert_eq!(result.unwrap_err(), DocumentError::StalePreview);
    assert_eq!(fixture.store.generation().unwrap(), restored.generation);
    assert_eq!(
        fixture
            .extensions
            .read_device(DeviceExtensionKey::UiPreferences)
            .await
            .unwrap()
            .unwrap()
            .expose()["locale"],
        "ja"
    );
    assert_eq!(
        fixture
            .store
            .set_ui_preferences_checked(ui_preferences("de", "small"), None)
            .await
            .unwrap_err(),
        DocumentError::StalePreview
    );
    fixture
        .store
        .set_ui_preferences_checked(
            ui_preferences("ja", "large"),
            fixture.extensions.read_ui_revision().await.unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        fixture.store.generation().unwrap().get(),
        restored.generation.get() + 1
    );
}

#[test]
fn preference_array_extensions_follow_stable_identity_across_ordinary_updates() {
    let fixture = Fixture::new();
    let path = fixture._temp.0.join("preferences.json");
    let mut raw = serde_json::to_value(fixture.repo.preferences.get()).unwrap();
    raw["stylePackHotkeys"] = json!([{"packId":"builtin.light","binding":{"primary":"L","modifiers":["ctrl"],"futureBinding":true},"futureHotkey":{"x":1}}]);
    write_document(&path, &serde_json::to_vec(&raw).unwrap());
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = !prefs.show_capsule)
        .unwrap();
    let saved: Value = serde_json::from_slice(&disk_document(&path)).unwrap();
    assert_eq!(saved["stylePackHotkeys"][0]["futureHotkey"], json!({"x":1}));
    assert_eq!(
        saved["stylePackHotkeys"][0]["binding"]["futureBinding"],
        true
    );
}

#[test]
fn first_sqlite_open_preserves_legacy_evidence_and_can_replay_registered_journal() {
    let temp = Temp::new();
    let path = temp.0.join("dictionary.json");
    let original = br#"[{"id":"before","phrase":"before"}]"#;
    crate::fs_ops::write(&path, original).unwrap();
    let gate = gate::open_for_data_dir(&temp.0).unwrap();
    let scope = SyncScope {
        service_origin: "https://sync.example.test".into(),
        owner_github_id: "42".into(),
        vault_id: uuid::Uuid::new_v4().to_string(),
        key_id: uuid::Uuid::new_v4().to_string(),
        device_id: "fixture-device".into(),
    };
    let id = state::scope_id(&scope).unwrap();
    let op = uuid::Uuid::new_v4().to_string();
    let permit = gate.try_exclusive().unwrap();
    permit.mark_restore_pending(&op, &id, &scope).unwrap();
    permit.mark_journal_ready(&op, &id).unwrap();
    drop(permit);
    let dictionary = crate::DictionaryStore::at_data_dir(&temp.0);
    let recovery = gate.try_exclusive_recovery().unwrap();
    assert_eq!(dictionary.sync_snapshot(&recovery).unwrap().len(), 1);
    dictionary.sync_replace_all(&[], &recovery).unwrap();
    assert!(dictionary.sync_snapshot(&recovery).unwrap().is_empty());
    assert_eq!(crate::fs_ops::read(&path).unwrap(), original);
}

#[test]
fn nonmatching_dictation_does_not_advance_cloud_generation() {
    let temp = Temp::new();
    let gate = gate::open_for_data_dir(&temp.0).unwrap();
    let dictionary = crate::DictionaryStore::at_data_dir(&temp.0);
    dictionary.add("example".into(), None).unwrap();
    let before = gate.generation().unwrap();
    assert_eq!(dictionary.record_hits("nonmatching sentence").unwrap(), 0);
    assert_eq!(gate.generation().unwrap(), before);
    assert_eq!(dictionary.record_hits("example").unwrap(), 1);
    assert_eq!(gate.generation().unwrap(), before.checked_next().unwrap());
}

#[test]
fn pending_restore_constructors_never_salvage_or_normalize_original_files() {
    let temp = Temp::new();
    let gate = gate::open_for_data_dir(&temp.0).unwrap();
    let permit = gate.try_exclusive().unwrap();
    let scope = SyncScope {
        service_origin: "https://sync.example.test".into(),
        owner_github_id: "42".into(),
        vault_id: uuid::Uuid::new_v4().to_string(),
        key_id: uuid::Uuid::new_v4().to_string(),
        device_id: "fixture-device".into(),
    };
    permit
        .mark_restore_pending(
            &uuid::Uuid::new_v4().to_string(),
            &state::scope_id(&scope).unwrap(),
            &scope,
        )
        .unwrap();
    let preferences = temp.0.join("preferences.json");
    let styles = temp.0.join("style-packs.json");
    write_document(
        &preferences,
        br#"{"defaultMode":"unknown-future-mode","streamingInsert":false}"#,
    );
    write_document(&styles, b"[]");
    let before = disk_document(&preferences);
    let _prefs = crate::preferences::PreferencesStore::at_data_dir_with_profile(
        &temp.0,
        &crate::PlatformProfile::portable(),
    )
    .unwrap();
    let style_store = crate::style_pack_store::StylePackStore::at_data_dir(&temp.0).unwrap();
    assert!(style_store.list().unwrap().is_empty());
    assert_eq!(disk_document(&preferences), before);
    assert_eq!(disk_document(&styles), b"[]");
    let names: Vec<String> = crate::fs_ops::read_dir(&temp.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .all(|name| !name.contains(".corrupt-") && !name.contains(".bak")),
        "pending restore must not rewrite the originals: {names:?}"
    );
}

#[tokio::test]
async fn ui_revision_cas_rejects_a_pre_restore_writer_even_when_values_are_identical() {
    let fixture = Fixture::new();
    let old = fixture.extensions.read_ui_revision().await.unwrap();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let desired =
        validate_sync_documents(before.documents.documents().clone(), Revision::new(3)).unwrap();
    fixture
        .store
        .restore_scope(desired, fixture.context(&before))
        .await
        .unwrap();
    assert_eq!(
        fixture
            .extensions
            .read_device(DeviceExtensionKey::UiPreferences)
            .await
            .unwrap()
            .unwrap(),
        ui_preferences("en", "medium")
    );
    assert_ne!(fixture.extensions.read_ui_revision().await.unwrap(), old);
    assert_eq!(
        fixture
            .store
            .set_ui_preferences_checked(ui_preferences("en", "large"), old)
            .await
            .unwrap_err(),
        DocumentError::StalePreview
    );
}

#[tokio::test]
async fn restoring_history_never_replaces_existing_local_media_availability_with_remote_flags() {
    let fixture = Fixture::new();
    let record: crate::types::DictationSession = serde_json::from_value(json!({
        "id":"local-recording","createdAt":"2026-09-26T00:00:00Z","source":"quick_note",
        "rawTranscript":"fixture","finalText":"fixture","mode":"raw","insertStatus":"notRequested",
        "hasAudioRecording":true, "references":[
            {"sequence":1,"kind":"image","imageIndex":1,"storedFile":"image-1.png"},
            {"sequence":2,"kind":"image","imageIndex":2,"storedFile":"image-2.png"}
        ]
    }))
    .unwrap();
    fixture
        .repo
        .history
        .append_with_retention(record, 0, None)
        .unwrap();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert_eq!(
        before
            .documents
            .documents()
            .documents
            .iter()
            .find(|doc| doc.kind == DocumentKind::History)
            .unwrap()
            .value["hasAudioRecording"],
        false
    );
    let mut desired = before.documents.documents().clone();
    let row = desired
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::History)
        .unwrap();
    let references = row.value["references"].as_array_mut().unwrap();
    assert!(references
        .iter()
        .all(|reference| reference.get("storedFile").is_none()));
    references[1]["name"] = json!("other.png");
    references.swap(0, 1);
    fixture
        .store
        .restore_scope(
            validate_sync_documents(desired, Revision::new(3)).unwrap(),
            fixture.context(&before),
        )
        .await
        .unwrap();
    let restored = fixture.repo.history.list().unwrap().pop().unwrap();
    assert_eq!(restored.has_audio_recording, Some(true));
    assert_eq!(restored.references[0].stored_file, None);
    assert_eq!(
        restored.references[1].stored_file.as_deref(),
        Some("image-1.png")
    );
}

#[tokio::test]
async fn constructing_store_binds_the_exact_gate_required_by_real_credential_operations() {
    let fixture = Fixture::new();
    let bound = fixture
        .credentials
        .bound_gate
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    assert!(Arc::ptr_eq(&bound, &fixture.store.inner.gate));
    *fixture.credentials.bound_gate.lock().unwrap() = None;
    assert!(fixture
        .credentials
        .export_sync_credentials_readonly()
        .await
        .is_err());
    fixture.credentials.bind_sync_gate(bound).unwrap();
    fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
}

#[tokio::test]
async fn failed_device_path_restore_restores_original_local_grant_without_exporting_it() {
    for fail_rollback in [false, true] {
        let fixture = Fixture::new();
        fixture
            .repo
            .preferences
            .update(|prefs| {
                prefs.coding_agent_enabled = true;
                prefs.coding_agent_exe = Some("/fixture/original-agent".into());
            })
            .unwrap();
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert!(!serde_json::to_string(before.documents.documents())
            .unwrap()
            .contains("codingAgentEnabled"));
        let mut desired = before.documents.documents().clone();
        desired
            .documents
            .iter_mut()
            .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "fixture-device")
            .unwrap()
            .value["preferences"]["codingAgentExe"] = json!("/fixture/never-run-imported-agent");
        fixture
            .credentials
            .failures
            .lock()
            .unwrap()
            .extend(if fail_rollback {
                vec![true, true, false]
            } else {
                vec![true, false]
            });
        assert!(fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .is_err());
        if fail_rollback {
            fixture.store.recover_registered().await.unwrap();
        }
        let prefs = fixture.repo.preferences.get();
        assert!(prefs.coding_agent_enabled);
        assert_eq!(
            prefs.coding_agent_exe.as_deref(),
            Some("/fixture/original-agent")
        );
    }
}

#[tokio::test]
async fn deleted_history_rollback_restores_all_local_audio_markers_and_keeps_wav_files() {
    for restart_recovery in [false, true] {
        let mut fixture = Fixture::new();
        let recording_dir = fixture._temp.0.join("recordings");
        crate::fs_ops::create_dir_all(&recording_dir).unwrap();
        let mut expected = std::collections::BTreeMap::new();
        let mut recording = None;
        for marker in [Some(true), Some(false), None] {
            let id = uuid::Uuid::new_v4().to_string();
            if marker == Some(true) {
                let path = recording_dir.join(format!("{id}.wav"));
                write_document(&path, b"fixture local recording remains untouched");
                recording = Some(path);
            }
            let row: crate::types::DictationSession = serde_json::from_value(json!({
                "id":id,"createdAt":"2026-09-26T00:00:00Z","rawTranscript":"fixture",
                "finalText":"fixture","mode":"raw","insertStatus":"inserted","hasAudioRecording":marker,
                "references":[{"sequence":1,"kind":"image","imageIndex":1,"storedFile":"image-1.png"}]
            })).unwrap();
            fixture
                .repo
                .history
                .append_with_retention(row, 0, None)
                .unwrap();
            expected.insert(id, marker);
        }
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert!(before
            .documents
            .documents()
            .documents
            .iter()
            .filter(|doc| doc.kind == DocumentKind::History)
            .all(|doc| doc.value["hasAudioRecording"] == false));
        let mut desired = before.documents.documents().clone();
        desired
            .documents
            .retain(|doc| doc.kind != DocumentKind::History);
        for id in expected.keys() {
            desired.tombstones.push(crate::local_documents::Tombstone {
                id: id.clone(),
                kind: DocumentKind::History,
                deleted_at: "2026-09-26T01:00:00Z".into(),
                base_revision: Revision::new(0),
            });
        }
        fixture
            .credentials
            .failures
            .lock()
            .unwrap()
            .extend(if restart_recovery {
                vec![true, true, false]
            } else {
                vec![true, false]
            });
        let result = fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await;
        assert_eq!(
            result.unwrap_err(),
            if restart_recovery {
                DocumentError::RecoveryRequired
            } else {
                DocumentError::RestoreRolledBack
            }
        );
        if restart_recovery {
            assert!(fixture.store.is_recovering());
            fixture = fixture.reopened();
            fixture.store.recover_registered().await.unwrap();
        }
        let history = fixture.repo.history.list().unwrap();
        assert!(history
            .iter()
            .all(|row| row.references[0].stored_file.as_deref() == Some("image-1.png")));
        let actual: std::collections::BTreeMap<_, _> = history
            .into_iter()
            .map(|record| (record.id, record.has_audio_recording))
            .collect();
        assert_eq!(actual,expected,"rollback must preserve true, false and unknown receiver-only markers after rows were removed");
        assert_eq!(
            crate::fs_ops::read(recording.unwrap()).unwrap(),
            b"fixture local recording remains untouched"
        );
        let exported = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert!(exported
            .documents
            .documents()
            .documents
            .iter()
            .filter(|doc| doc.kind == DocumentKind::History)
            .all(|doc| doc.value["hasAudioRecording"] == false));
        assert_eq!(fixture.store.generation().unwrap(), before.generation);
        assert!(!fixture.store.is_recovering());
    }
}

#[tokio::test]
async fn remote_history_audio_true_cannot_create_local_media_availability() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::History,
        "foreign-recording",
        json!({"id":"foreign-recording","createdAt":"2026-09-26T00:00:00Z","rawTranscript":"fixture","finalText":"fixture","mode":"raw","insertStatus":"inserted","hasAudioRecording":true,"sortIndex":0}),
    );
    assert_eq!(
        validate_sync_documents(desired, Revision::new(3)).unwrap_err(),
        DocumentError::ExcludedField
    );
    assert!(fixture
        .repo
        .history
        .read_entry("foreign-recording")
        .unwrap()
        .is_none());
    assert!(!fixture.store.is_recovering());
}

#[tokio::test]
async fn restore_requires_bound_runtime_effects_before_local_writes() {
    let fixture = Fixture::new();
    *fixture.store.inner.runtime_effects.lock().unwrap() = None;
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    assert_eq!(
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap_err(),
        DocumentError::Unsupported
    );
    assert_eq!(fixture.store.generation().unwrap(), before.generation);
    assert!(!fixture.store.is_recovering());
    assert!(!fixture.extensions.key_requested.load(Ordering::Acquire));
    assert!(fixture.effects.targets.lock().unwrap().is_empty());
}

#[tokio::test]
async fn runtime_effects_are_awaited_under_the_exclusive_and_runtime_fences() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    *fixture.effects.wait.lock().unwrap() = Some(barrier.clone());
    let store = fixture.store.clone();
    let context = fixture.context(&before);
    let restore =
        tokio::spawn(async move { store.restore_scope(validate(desired), context).await });
    barrier.wait().await;
    assert!(!restore.is_finished());
    assert!(fixture.store.is_recovering());
    assert!(fixture.store.ensure_runtime_available().is_err());
    assert!(fixture
        .repo
        .preferences
        .update(|prefs| prefs.show_capsule = false)
        .is_err());
    barrier.wait().await;
    let result = restore.await.unwrap().unwrap();
    assert_eq!(result.generation.get(), before.generation.get() + 1);
    assert!(!fixture.store.is_recovering());
    assert_eq!(fixture.effects.targets.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn effects_failure_rolls_back_and_final_local_grants_are_applied_again() {
    for startup_recovery in [false, true] {
        let mut fixture = Fixture::new();
        fixture
            .repo
            .preferences
            .update(|prefs| {
                prefs.coding_agent_enabled = true;
                prefs.coding_agent_exe = Some("/fixture/original".into());
            })
            .unwrap();
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut desired = before.documents.documents().clone();
        desired
            .documents
            .iter_mut()
            .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "fixture-device")
            .unwrap()
            .value["preferences"]["codingAgentExe"] = json!("/fixture/new-program");
        fixture
            .effects
            .failures
            .lock()
            .unwrap()
            .extend(if startup_recovery {
                vec![true, true, false, false]
            } else {
                vec![true, false, false]
            });
        assert_eq!(
            fixture
                .store
                .restore_scope(validate(desired), fixture.context(&before))
                .await
                .unwrap_err(),
            if startup_recovery {
                DocumentError::RecoveryRequired
            } else {
                DocumentError::RestoreRolledBack
            }
        );
        if startup_recovery {
            assert!(fixture.store.is_recovering());
            fixture = fixture.reopened();
            fixture.store.recover_registered().await.unwrap();
        }
        let applied = fixture.effects.targets.lock().unwrap();
        assert!(!applied[0].coding_agent_enabled);
        assert_eq!(
            applied[0].coding_agent_exe.as_deref(),
            Some("/fixture/new-program")
        );
        let final_target = applied.last().unwrap();
        assert!(final_target.coding_agent_enabled);
        assert_eq!(
            final_target.coding_agent_exe.as_deref(),
            Some("/fixture/original")
        );
        assert_eq!(fixture.store.generation().unwrap(), before.generation);
        assert!(!fixture.store.is_recovering());
    }
}

#[tokio::test]
async fn launch_at_login_is_excluded_and_preserves_the_receivers_local_setting() {
    let fixture = Fixture::new();
    fixture
        .repo
        .preferences
        .update(|prefs| {
            prefs.launch_at_login = true;
            prefs.testing_features_enabled = true;
        })
        .unwrap();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let encoded = serde_json::to_string(before.documents.documents()).unwrap();
    assert!(!encoded.contains("launchAtLogin"));
    assert!(!encoded.contains("testingFeaturesEnabled"));
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    assert!(fixture.repo.preferences.get().launch_at_login);
    assert!(fixture.repo.preferences.get().testing_features_enabled);
    assert!(
        fixture
            .effects
            .targets
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .launch_at_login
    );
}

#[tokio::test]
async fn pending_recovery_without_effects_never_reads_key_or_changes_its_durable_markers() {
    let fixture = Fixture::new();
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    fixture
        .credentials
        .failures
        .lock()
        .unwrap()
        .extend([true, true]);
    assert_eq!(
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap_err(),
        DocumentError::RecoveryRequired
    );
    let directory = fixture._temp.0.join("encrypted-sync");
    let journal = crate::fs_ops::read_dir(&directory)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| entry.file_name().to_string_lossy().starts_with("restore-"))
        .unwrap()
        .path();
    let generation = crate::fs_ops::read(directory.join("generation.json")).unwrap();
    let sealed = crate::fs_ops::read(&journal).unwrap();
    let effects_calls = fixture.effects.targets.lock().unwrap().len();
    *fixture.store.inner.runtime_effects.lock().unwrap() = None;
    fixture
        .extensions
        .key_requested
        .store(false, Ordering::Release);
    assert_eq!(
        fixture.store.recover_registered().await.unwrap_err(),
        DocumentError::Unsupported
    );
    assert!(!fixture.extensions.key_requested.load(Ordering::Acquire));
    assert_eq!(
        crate::fs_ops::read(directory.join("generation.json")).unwrap(),
        generation
    );
    assert_eq!(crate::fs_ops::read(journal).unwrap(), sealed);
    assert_eq!(fixture.effects.targets.lock().unwrap().len(), effects_calls);
    assert!(fixture.store.is_recovering());
}

#[test]
fn setup_prompt_store_probe_requires_idle_runtime_and_no_active_writer() {
    let fixture = Fixture::new();
    assert!(fixture.store.setup_prompt_state().unwrap().is_some());
    let writing = fixture.store.inner.gate.begin_mutation().unwrap();
    assert!(fixture.store.setup_prompt_state().unwrap().is_none());
    writing.abort_unmodified().unwrap();
    *fixture.store.inner.runtime_idle.lock().unwrap() = Some(Arc::new(|| false));
    assert!(fixture.store.setup_prompt_state().unwrap().is_none());
    *fixture.store.inner.runtime_idle.lock().unwrap() = Some(Arc::new(|| true));
    fixture.store.inner.restoring.store(true, Ordering::Release);
    assert!(fixture.store.setup_prompt_state().unwrap().is_none());
    fixture
        .store
        .inner
        .restoring
        .store(false, Ordering::Release);
    assert!(fixture.store.setup_prompt_state().unwrap().is_some());
}

#[tokio::test]
async fn review_redacted_import_new_channel_with_public_settings() {
    let source = Fixture::new();
    *source.credentials.value.lock().unwrap() = SyncCredentials {
        channels: vec![serde_json::from_value(json!({"id":"custom","namespace":"llm","providerType":"requesty","name":"Custom","enabled":true,"order":0,"active":true})).unwrap()],
        credentials: vec![serde_json::from_value(json!({"channelId":"custom","namespace":"llm","accounts":{"ark.api_key":"sender-secret","ark.endpoint":"https://example.test/v1","ark.model_id":"model"}})).unwrap()],
    };
    let artifact = source
        .store
        .export_local_bundle(BundleExportOptions::default())
        .await
        .unwrap();
    let target = Fixture::new();
    let preview = target
        .store
        .preview_local_bundle(&artifact.bytes, None, RestoreMode::Replace)
        .await
        .unwrap();
    let choices: Vec<_> = preview
        .conflicts
        .iter()
        .map(|conflict| ConflictChoice {
            conflict_id: conflict.conflict_id.clone(),
            side: ConflictSide::Remote,
        })
        .collect();
    let result = target
        .store
        .import_local_bundle(
            &artifact.bytes,
            None,
            RestoreMode::Replace,
            &choices,
            Some(preview.observed_generation),
            None,
        )
        .await;
    assert!(
        result.is_ok(),
        "redacted new channel restore failed: {:?}",
        result
    );
}

#[tokio::test]
async fn review_replace_honors_keep_local_credentials() {
    let source = Fixture::new();
    let target = Fixture::new();
    for (fixture, secret) in [(&source, "sender-secret"), (&target, "receiver-secret")] {
        *fixture.credentials.value.lock().unwrap() = SyncCredentials {
            channels: vec![serde_json::from_value(json!({"id":"custom","namespace":"llm","providerType":"requesty","name":"Custom","enabled":true,"order":0,"active":true})).unwrap()],
            credentials: vec![serde_json::from_value(json!({"channelId":"custom","namespace":"llm","accounts":{"ark.api_key":secret}})).unwrap()],
        };
    }
    let artifact = source
        .store
        .export_local_bundle(BundleExportOptions {
            mode: crate::local_migration_bundle::BundleMode::PersonalMigration,
            credential_policy: crate::local_migration_bundle::CredentialPolicy::PasswordEncrypted,
            password: Some(BundlePassword::new("password").unwrap()),
            ..BundleExportOptions::default()
        })
        .await
        .unwrap();
    let preview = target
        .store
        .preview_local_bundle(
            &artifact.bytes,
            Some(BundlePassword::new("password").unwrap()),
            RestoreMode::Replace,
        )
        .await
        .unwrap();
    let choices: Vec<_> = preview
        .conflicts
        .iter()
        .map(|conflict| ConflictChoice {
            conflict_id: conflict.conflict_id.clone(),
            side: crate::local_documents::ConflictSide::Local,
        })
        .collect();
    assert!(!choices.is_empty());
    target
        .store
        .import_local_bundle(
            &artifact.bytes,
            Some(BundlePassword::new("password").unwrap()),
            RestoreMode::Replace,
            &choices,
            Some(preview.observed_generation),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        target.credentials.value.lock().unwrap().credentials[0].accounts["ark.api_key"],
        "receiver-secret",
        "keep-local choice was ignored"
    );
}

#[tokio::test]
async fn review_rejects_invalid_android_preferences_before_core_commit() {
    let source = Fixture::new();
    let captured = source
        .store
        .export_scope(source.scope.clone())
        .await
        .unwrap();
    let mut set = captured.documents.documents().clone();
    set_doc(
        &mut set,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    set_doc(
        &mut set,
        DocumentKind::UiPreferences,
        "androidPortableSettings",
        json!({
            "schemaVersion":1,"learningPrivacyVersion":1,"preferences":{"themeMode":"INVALID_THEME"},"strokeFrequency":{},"pinyinLearnedPhrases":{}
        }),
    );
    let artifact = export_validated_bundle(&validate(set), BundleExportOptions::default()).unwrap();
    let target = Fixture::new();
    let result = target
        .store
        .import_local_bundle(
            &artifact.bytes,
            None,
            RestoreMode::Replace,
            &[],
            Some(target.store.generation().unwrap()),
            None,
        )
        .await;
    let committed_theme = target.repo.preferences.get().theme_mode;
    assert!(
        result.is_err(),
        "invalid Android preference accepted and core theme committed as {:?}",
        committed_theme
    );
}

mod local_migration;

fn step3_profile(profile: crate::PlatformProfile) -> crate::PlatformProfile {
    profile.with_preference_extensions(
        [
            ("visible", false, false),
            ("localRules", true, false),
            ("hostRules", true, true),
            ("privateKey", true, true),
            ("roSync", false, true),
        ]
        .map(|(key, editable, syncable)| crate::PreferenceExtensionSpec {
            key: key.into(),
            editable,
            syncable,
        })
        .into(),
    )
}

fn step3_doc<'a>(set: &'a DocumentSet, kind: DocumentKind, id: &str) -> &'a LogicalDocument {
    set.documents
        .iter()
        .find(|doc| doc.kind == kind && doc.id == id)
        .unwrap()
}

fn set_future_style_mode(set: &mut DocumentSet, mode: &str) {
    let prompts = set
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::Preferences && doc.id == "customStylePrompts")
        .unwrap();
    prompts.value["futureMode"] = json!(mode);
}

#[test]
fn pending_recovery_salvages_with_the_injected_profile_without_backup_or_disk_write() {
    for mut profile in [
        HostProfiles::windows(),
        HostProfiles::macos(false),
        HostProfiles::android(false),
    ] {
        profile.default_asr_provider = "pending-profile-provider".into();
        let fixture = Fixture::with_profile(profile.clone(), "fixture-device", "macos");
        let permit = fixture.store.inner.gate.try_exclusive().unwrap();
        permit
            .mark_restore_pending(
                &uuid::Uuid::new_v4().to_string(),
                &state::scope_id(&fixture.scope).unwrap(),
                &fixture.scope,
            )
            .unwrap();
        let path = fixture._temp.0.join("preferences.json");
        let bytes = br#"{"defaultMode":"corrupt","hotkey":{"mode":"hold"},"diskOnly":[{"nested":1},{"nested":2}]}"#;
        write_document(&path, bytes);
        assert!(gate::recovery_pending_for_path(&path));
        let names_before: std::collections::BTreeSet<_> = crate::fs_ops::read_dir(&fixture._temp.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let store =
            crate::PreferencesStore::at_data_dir_with_profile(&fixture._temp.0, &profile).unwrap();
        assert_eq!(store.get().active_asr_provider, "pending-profile-provider");
        assert_eq!(
            store.get().hotkey.trigger,
            profile.hotkeys.default_legacy_trigger
        );
        assert_eq!(disk_document(&path), bytes);
        let names_after: std::collections::BTreeSet<_> = crate::fs_ops::read_dir(&fixture._temp.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|name| !name.to_string_lossy().contains(".sqlite3"))
            .collect();
        let names_before: std::collections::BTreeSet<_> = names_before
            .into_iter()
            .filter(|name| !name.to_string_lossy().contains(".sqlite3"))
            .collect();
        assert_eq!(names_after, names_before);
        assert!(names_after
            .iter()
            .all(|name| !name.to_string_lossy().starts_with("preferences.corrupt-")));
    }
}

#[test]
fn strict_update_reread_and_sync_replace_use_the_stores_profile_and_validate_before_writing() {
    let mut profile = step3_profile(HostProfiles::linux());
    profile.default_asr_provider = "strict-profile-provider".into();
    let fixture = Fixture::with_profile(profile.clone(), "fixture-device", "linux");
    let path = fixture._temp.0.join("preferences.json");
    let mut raw = json!({"hotkey":{"mode":"hold"},"hostRules":{"disk":true},
        "localRules":{"local":true},"diskOnly":[{"nested":1},{"nested":2}]});
    raw[concat!("qa", "Hotkey")] = json!({"primary":"F9","modifiers":["ctrl"]});
    write_document(&path, &serde_json::to_vec(&raw).unwrap());
    fixture
        .repo
        .preferences
        .update(|prefs| {
            assert_eq!(prefs.active_asr_provider, "strict-profile-provider");
            assert_eq!(prefs.hotkey.trigger, profile.hotkeys.default_legacy_trigger);
            assert!(prefs.qa_hotkey.is_some());
            assert_eq!(prefs.host_extensions["hostRules"], json!({"disk":true}));
            prefs.show_capsule = false;
        })
        .unwrap();
    let permit = fixture.store.inner.gate.try_exclusive().unwrap();
    let mut target = json!({"hotkey":{"mode":"hold"},"hostRules":[{"restored":true}]});
    target[concat!("qa", "Hotkey")] = raw[concat!("qa", "Hotkey")].clone();
    fixture
        .repo
        .preferences
        .sync_replace_raw(target.clone(), &permit)
        .unwrap();
    let restored = fixture.repo.preferences.get();
    assert_eq!(restored.active_asr_provider, "strict-profile-provider");
    assert_eq!(
        restored.hotkey.trigger,
        profile.hotkeys.default_legacy_trigger
    );
    assert!(restored.qa_hotkey.is_some());
    assert_eq!(
        restored.host_extensions["hostRules"],
        json!([{"restored":true}])
    );
    assert_eq!(
        restored.host_extensions["localRules"],
        json!({"local":true})
    );
    let bytes = disk_document(&path);
    target["remoteInputPort"] = json!(100000);
    assert_eq!(
        fixture
            .repo
            .preferences
            .sync_replace_raw(target, &permit)
            .unwrap_err()
            .code,
        BackendErrorCode::Persistence
    );
    assert_eq!(disk_document(&path), bytes);
    assert_eq!(
        serde_json::to_value(fixture.repo.preferences.get()).unwrap(),
        serde_json::to_value(restored).unwrap()
    );
}

#[tokio::test]
async fn disk_only_preferences_survive_self_and_peer_restore_without_entering_sync() {
    let receiver = Fixture::with_profile(HostProfiles::linux(), "receiver", "linux");
    let path = receiver._temp.0.join("preferences.json");
    let local =
        json!({"futureRules": [{"v": 1}], "localApiToken": "secret", "privateKey": "local"});
    let mut raw = serde_json::to_value(receiver.repo.preferences.get()).unwrap();
    raw.as_object_mut()
        .unwrap()
        .extend(local.as_object().unwrap().clone());
    raw["customStylePrompts"]["futureMode"] = json!("keep");
    raw["audioDsp"]["gainDb"] = json!(7);
    raw["audioDsp"]["futureControl"] = json!("local");
    write_document(&path, &serde_json::to_vec(&raw).unwrap());

    let peer = Fixture::with_profile(HostProfiles::linux(), "peer", "linux");
    let remote = peer.store.export_scope(peer.scope.clone()).await.unwrap();
    for from_peer in [false, true] {
        let current = receiver
            .store
            .export_scope(receiver.scope.clone())
            .await
            .unwrap();
        for key in local.as_object().unwrap().keys() {
            assert!(current
                .documents
                .documents()
                .documents
                .iter()
                .all(|doc| &doc.id != key));
        }
        let incoming = if from_peer {
            let mut incoming = remote.documents.documents().clone();
            set_future_style_mode(&mut incoming, "from-peer");
            set_doc(
                &mut incoming,
                DocumentKind::Preferences,
                "remoteFuture",
                json!([2]),
            );
            incoming
        } else {
            current.documents.documents().clone()
        };
        let restored = receiver
            .store
            .restore_scope(validate(incoming), receiver.context(&current))
            .await
            .unwrap();
        let disk: Value = serde_json::from_slice(&disk_document(&path)).unwrap();
        let retained = state::ScopeState::decode(
            &receiver.scope,
            receiver
                .extensions
                .read_scope(receiver.scope.clone())
                .await
                .unwrap(),
        )
        .unwrap();
        for (key, value) in local.as_object().unwrap() {
            assert_eq!(disk.get(key), Some(value));
            assert!(retained.retained_documents.iter().all(|doc| &doc.id != key));
            assert!(restored
                .documents
                .documents()
                .documents
                .iter()
                .all(|doc| &doc.id != key));
        }
        let mode = if from_peer { "from-peer" } else { "keep" };
        let prompts = step3_doc(
            restored.documents.documents(),
            DocumentKind::Preferences,
            "customStylePrompts",
        );
        assert_eq!(prompts.value["futureMode"], mode);
        assert_eq!(disk["customStylePrompts"]["futureMode"], mode);
        assert_eq!(disk["audioDsp"]["gainDb"], 7);
        assert_eq!(disk["audioDsp"]["futureControl"], "local");
        assert_eq!(receiver.repo.preferences.get().audio_dsp.gain_db, 7);
        assert!(disk.get("remoteFuture").is_none());
        if from_peer {
            let remote_doc = step3_doc(
                restored.documents.documents(),
                DocumentKind::Preferences,
                "remoteFuture",
            );
            assert_eq!(remote_doc.value, json!([2]));
            assert!(retained.retained_documents.contains(remote_doc));
        }
    }
}

#[tokio::test]
async fn failed_peer_restore_removes_a_nested_field_absent_from_the_before_image() {
    let receiver = Fixture::with_profile(HostProfiles::linux(), "receiver", "linux");
    let peer = Fixture::with_profile(HostProfiles::linux(), "peer", "linux");
    let before = receiver.export().await;
    let prompts = step3_doc(
        before.documents.documents(),
        DocumentKind::Preferences,
        "customStylePrompts",
    );
    assert!(prompts.value.get("futureMode").is_none());
    let remote = peer.export().await;
    let mut after = remote.documents.documents().clone();
    set_future_style_mode(&mut after, "from-peer");
    // The credential write fails after native preferences have been replaced.
    receiver
        .credentials
        .failures
        .lock()
        .unwrap()
        .push_back(true);
    let result = receiver
        .store
        .restore_scope(validate(after), receiver.context(&before))
        .await;
    assert_eq!(result.unwrap_err(), DocumentError::RestoreRolledBack);
    assert!(!receiver.store.is_recovering());
    assert_eq!(
        receiver.disk_preferences()["customStylePrompts"],
        prompts.value
    );
    let restored = receiver.export().await;
    assert_eq!(
        restored.documents.documents().documents,
        before.documents.documents().documents
    );
}

#[tokio::test]
async fn four_tier_extensions_export_restore_and_generation_follow_declared_sync_rights() {
    let profile = step3_profile(HostProfiles::windows());
    assert!(!profile
        .preference_extension("privateKey")
        .unwrap()
        .permits_sync());
    let device_id = uuid::Uuid::new_v4().to_string();
    let fixture = Fixture::with_profile(profile, &device_id, "windows");
    let changes = fixture.store.changes();
    let generation = fixture.store.generation().unwrap();
    for key in ["visible", "localRules", "privateKey", "roSync"] {
        fixture
            .repo
            .preferences
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert(key.into(), json!({"local":key}));
            })
            .unwrap();
        assert_eq!(fixture.store.generation().unwrap(), generation);
        // LocalOnly commits deliberately do not publish a sync wake-up.
        assert!(!changes.has_changed().unwrap());
    }
    let mut edit = fixture.repo.preferences.get();
    assert_eq!(
        serde_json::to_value(&edit).unwrap()["roSync"],
        json!({"local": "roSync"})
    );
    edit.host_extensions
        .insert("roSync".into(), json!("user edit"));
    assert_eq!(
        fixture.repo.preferences.set(edit).unwrap_err().code,
        BackendErrorCode::InvalidArgument
    );
    assert_eq!(fixture.store.generation().unwrap(), generation);
    fixture
        .repo
        .preferences
        .update(|prefs| {
            prefs
                .host_extensions
                .insert("hostRules".into(), json!([{"rule":"local"}]));
        })
        .unwrap();
    assert_eq!(
        fixture.store.generation().unwrap().get(),
        generation.get() + 1
    );
    assert_eq!(changes.borrow().origin, ChangeOrigin::User);
    let captured = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let set = captured.documents.documents();
    assert_eq!(
        step3_doc(set, DocumentKind::Preferences, "hostRules").value,
        json!([{"rule":"local"}])
    );
    for key in ["visible", "localRules", "privateKey", "roSync"] {
        assert!(!set
            .documents
            .iter()
            .any(|doc| doc.kind == DocumentKind::Preferences && doc.id == key));
    }
    assert!(
        step3_doc(set, DocumentKind::DeviceProfile, &device_id).value["preferences"]
            .get("hostRules")
            .is_none()
    );
    let sync_root = fixture._temp.0.join("encrypted-sync");
    crate::fs_ops::create_dir_all(&sync_root).unwrap();
    crate::fs_ops::write(sync_root.join("device-id"), &device_id).unwrap();
    let backend = crate::OpenLessBackend::new_with_repositories(
        crate::BackendConfig {
            data_dir: fixture._temp.0.clone(),
            platform_profile: fixture.repo.preferences.platform_profile().clone(),
            ..crate::BackendConfig::default()
        },
        crate::BackendDependencies::unsupported(),
        fixture.repo.clone(),
    )
    .unwrap();
    for tombstone in [false, true] {
        let before = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut desired = before.documents.documents().clone();
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            "hostRules",
            json!([{"rule":"remote"}]),
        );
        for key in ["visible", "localRules", "roSync"] {
            if tombstone {
                desired.tombstones.push(crate::local_documents::Tombstone {
                    id: key.into(),
                    kind: DocumentKind::Preferences,
                    deleted_at: "2026-11-30T00:00:00Z".into(),
                    base_revision: Revision::new(0),
                });
            } else {
                set_doc(
                    &mut desired,
                    DocumentKind::Preferences,
                    key,
                    json!("remote"),
                );
            }
        }
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap();
        let live = fixture.repo.preferences.get();
        assert_eq!(
            live.host_extensions["hostRules"],
            json!([{"rule":"remote"}])
        );
        assert_eq!(
            backend.get_preferences().host_extensions["hostRules"],
            json!([{"rule":"remote"}])
        );
        for key in ["visible", "localRules", "privateKey", "roSync"] {
            assert_eq!(live.host_extensions[key], json!({"local":key}));
        }
        let saved: Value =
            serde_json::from_slice(&disk_document(&fixture._temp.0.join("preferences.json")))
                .unwrap();
        assert_eq!(saved["hostRules"], live.host_extensions["hostRules"]);
        let again = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        assert!(again
            .documents
            .documents()
            .tombstones
            .iter()
            .all(|mark| !matches!(mark.id.as_str(), "localRules" | "visible" | "roSync")));
        assert!(again
            .documents
            .documents()
            .documents
            .iter()
            .all(|doc| doc.id != "roSync"));
    }
    // Excluded names cannot enter a validated remote set, even as tombstones.
    let mut invalid = captured.documents.documents().clone();
    set_doc(
        &mut invalid,
        DocumentKind::Preferences,
        "privateKey",
        json!("remote"),
    );
    assert_eq!(
        validate_sync_documents(invalid, Revision::new(3)).unwrap_err(),
        DocumentError::ExcludedField
    );
    for (kind, id) in [
        (DocumentKind::Preferences, "privateKey"),
        (DocumentKind::Preferences, "macosCompositionInput"),
        (DocumentKind::Preferences, "microphoneDeviceName"),
        (DocumentKind::UiPreferences, "privateKey"),
    ] {
        let mut invalid = captured.documents.documents().clone();
        invalid.tombstones.push(Tombstone {
            id: id.into(),
            kind,
            deleted_at: "2026-11-30T00:00:00Z".into(),
            base_revision: Revision::new(0),
        });
        assert_eq!(
            validate_sync_documents(invalid, Revision::new(3)).unwrap_err(),
            DocumentError::ExcludedField
        );
        assert!(!fixture.store.permits_sync_document(kind, id));
    }
}

#[tokio::test]
async fn withdrawn_preference_declaration_preserves_the_peers_value_through_merge() {
    let profile = step3_profile(HostProfiles::linux());
    let kind = DocumentKind::Preferences;
    for peer_updated in [false, true] {
        let a = Fixture::with_profile(profile.clone(), "device-a", "linux");
        let b = Fixture::with_profile(profile.clone(), "device-b", "linux");
        let original = json!([{"v": 1}]);
        a.repo
            .preferences
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert("hostRules".into(), original.clone());
            })
            .unwrap();
        let baseline = establish_shared_baseline(&a, &b).await;
        assert_eq!(
            step3_doc(baseline.documents(), kind, "hostRules").value,
            original
        );
        assert_eq!(
            b.repo.preferences.get().host_extensions["hostRules"],
            original
        );

        let path = a._temp.0.join("preferences.json");
        let bytes = disk_document(&path);
        let a = a.reopened_with_profile(HostProfiles::linux());
        assert!(!a
            .repo
            .preferences
            .get()
            .host_extensions
            .contains_key("hostRules"));
        let mut export_a = a.export().await;
        assert_eq!(disk_document(&path), bytes);
        let mut local_disk = original.clone();
        let peer_value = if peer_updated {
            // A exports its historical baseline even after a private disk edit.
            let mut disk: Value = serde_json::from_slice(&bytes).unwrap();
            local_disk = json!([{"v": 99}]);
            disk["hostRules"] = local_disk.clone();
            let edited = serde_json::to_vec(&disk).unwrap();
            write_document(&path, &edited);
            export_a = a.export().await;
            assert_eq!(disk_document(&path), edited);
            let updated = json!([{"v": 2}]);
            b.repo
                .preferences
                .update(|prefs| {
                    prefs
                        .host_extensions
                        .insert("hostRules".into(), updated.clone());
                })
                .unwrap();
            updated
        } else {
            original.clone()
        };
        let set = export_a.documents.documents();
        assert!(set
            .tombstones
            .iter()
            .all(|mark| mark.kind != kind || mark.id != "hostRules"));
        assert_eq!(step3_doc(set, kind, "hostRules").value, original);
        let export_b = b.export().await;
        let preview =
            diff_sync_documents(Some(&baseline), &export_a.documents, &export_b.documents).unwrap();
        assert!(preview.conflicts().is_empty());
        let merged = preview.resolve(&[]).unwrap();
        assert_eq!(
            step3_doc(merged.documents(), kind, "hostRules").value,
            peer_value
        );
        let restored = a
            .store
            .restore_scope(merged.clone(), a.context(&export_a))
            .await
            .unwrap();
        assert_eq!(
            step3_doc(restored.documents.documents(), kind, "hostRules").value,
            peer_value
        );
        assert!(!a
            .repo
            .preferences
            .get()
            .host_extensions
            .contains_key("hostRules"));
        assert_eq!(a.disk_preferences()["hostRules"], local_disk);
        b.store
            .restore_scope(merged, b.context(&export_b))
            .await
            .unwrap();
        assert_eq!(
            b.repo.preferences.get().host_extensions["hostRules"],
            peer_value
        );
        assert_eq!(b.disk_preferences()["hostRules"], peer_value);
    }
}

async fn establish_shared_baseline(a: &Fixture, b: &Fixture) -> ValidatedSyncDocuments {
    let exported = a.export().await;
    let baseline = validate(exported.documents.documents().clone());
    let receiver = b.export().await;
    b.store
        .restore_scope(baseline.clone(), b.context(&receiver))
        .await
        .unwrap();
    for device in [a, b] {
        device
            .store
            .record_baseline(
                device.scope.clone(),
                baseline.documents().clone(),
                baseline.observed_revision(),
            )
            .await
            .unwrap();
    }
    baseline
}

#[tokio::test]
async fn clearing_the_optional_translation_tap_count_removes_it_on_the_peer() {
    let a = Fixture::with_profile(HostProfiles::linux(), "device-a", "linux");
    let b = Fixture::with_profile(HostProfiles::linux(), "device-b", "linux");
    a.repo
        .preferences
        .update(|prefs| {
            prefs.translation_shift_tap_count = std::num::NonZeroU8::new(2);
        })
        .unwrap();
    let baseline = establish_shared_baseline(&a, &b).await;
    let id = "translationShiftTapCount";
    assert_eq!(
        step3_doc(baseline.documents(), DocumentKind::Preferences, id).value,
        2
    );
    assert_eq!(
        b.repo.preferences.get().translation_shift_tap_count,
        std::num::NonZeroU8::new(2)
    );
    a.repo
        .preferences
        .update(|prefs| prefs.translation_shift_tap_count = None)
        .unwrap();
    let cleared = a.export().await;
    let mark = cleared
        .documents
        .documents()
        .tombstones
        .iter()
        .find(|mark| mark.kind == DocumentKind::Preferences && mark.id == id)
        .unwrap();
    let current = b.export().await;
    let preview =
        diff_sync_documents(Some(&baseline), &cleared.documents, &current.documents).unwrap();
    assert!(preview.conflicts().is_empty());
    let restored = b
        .store
        .restore_scope(preview.resolve(&[]).unwrap(), b.context(&current))
        .await
        .unwrap();
    assert!(restored.documents.documents().tombstones.contains(mark));
    assert!(b
        .repo
        .preferences
        .get()
        .translation_shift_tap_count
        .is_none());
    assert!(b.disk_preferences().get(id).is_none());

    // The receiver's before image for a first insertion can lack both a value and a tombstone.
    let fresh = Fixture::with_profile(HostProfiles::linux(), "fresh", "linux");
    let empty = fresh.export().await;
    fresh.credentials.failures.lock().unwrap().push_back(true);
    let result = fresh
        .store
        .restore_scope(baseline, fresh.context(&empty))
        .await;
    assert_eq!(result.unwrap_err(), DocumentError::RestoreRolledBack);
    assert!(fresh
        .repo
        .preferences
        .get()
        .translation_shift_tap_count
        .is_none());
    assert!(!fresh.store.is_recovering());
}

#[tokio::test]
async fn retained_extension_promotes_once_after_a_profile_upgrade_but_local_only_stays_local() {
    let fixture = Fixture::with_profile(HostProfiles::macos(false), "fixture-device", "macos");
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    for key in ["hostRules", "localRules"] {
        set_doc(
            &mut desired,
            DocumentKind::Preferences,
            key,
            json!([{"retained":key}]),
        );
    }
    fixture
        .store
        .restore_scope(validate(desired), fixture.context(&before))
        .await
        .unwrap();
    assert!(fixture.repo.preferences.get().host_extensions.is_empty());
    let retained = state::ScopeState::decode(
        &fixture.scope,
        fixture
            .extensions
            .read_scope(fixture.scope.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(retained
        .retained_documents
        .iter()
        .any(|doc| doc.id == "hostRules"));
    let fixture = fixture.reopened_with_profile(step3_profile(HostProfiles::macos(false)));
    fixture
        .repo
        .preferences
        .update(|prefs| {
            prefs
                .host_extensions
                .insert("localRules".into(), json!("receiver local"));
        })
        .unwrap();
    let promoted = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(promoted.materialized_preferences);
    assert_eq!(
        fixture.repo.preferences.get().host_extensions["hostRules"],
        json!([{"retained":"hostRules"}])
    );
    assert_eq!(
        fixture.repo.preferences.get().host_extensions["localRules"],
        "receiver local"
    );
    assert!(promoted
        .documents
        .documents()
        .documents
        .iter()
        .all(|doc| doc.id != "localRules"));
    let retained = state::ScopeState::decode(
        &fixture.scope,
        fixture
            .extensions
            .read_scope(fixture.scope.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(retained
        .retained_documents
        .iter()
        .all(|doc| doc.id != "hostRules" && doc.id != "localRules"));
    let again = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    assert!(!again.materialized_preferences);
    assert_eq!(again.generation, promoted.generation);
}

#[tokio::test]
async fn macos_to_windows_restore_transfers_portable_extensions_and_retains_foreign_profile_verbatim(
) {
    let source = Fixture::with_profile(
        step3_profile(HostProfiles::macos(false)),
        "mac-device",
        "macos",
    );
    let target = Fixture::with_profile(
        step3_profile(HostProfiles::windows()),
        "win-device",
        "windows",
    );
    source
        .repo
        .preferences
        .update(|prefs| {
            prefs.theme_mode = crate::shared_types::ThemeMode::Dark;
            prefs.microphone_device_name = "mac microphone".into();
            prefs
                .host_extensions
                .insert("hostRules".into(), json!([{"portable":true}]));
            prefs
                .host_extensions
                .insert("localRules".into(), json!("sender local"));
        })
        .unwrap();
    target
        .repo
        .preferences
        .update(|prefs| {
            prefs.microphone_device_name = "windows microphone".into();
            prefs
                .host_extensions
                .insert("localRules".into(), json!("receiver local"));
            prefs
                .host_extensions
                .insert("privateKey".into(), json!("receiver secret"));
        })
        .unwrap();
    let exported = source
        .store
        .export_scope(source.scope.clone())
        .await
        .unwrap();
    let mut incoming = exported.documents.documents().clone();
    let foreign = incoming
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "mac-device")
        .unwrap();
    foreign.value["preferences"]["dictationReferenceKey"] = json!({"foreign":true});
    let foreign = foreign.clone();
    let before = target
        .store
        .export_scope(target.scope.clone())
        .await
        .unwrap();
    let receiver_profile = step3_doc(
        before.documents.documents(),
        DocumentKind::DeviceProfile,
        "win-device",
    )
    .clone();
    target
        .store
        .restore_scope(validate(incoming), target.context(&before))
        .await
        .unwrap();
    let live = target.repo.preferences.get();
    assert_eq!(live.theme_mode, crate::shared_types::ThemeMode::Dark);
    assert_eq!(live.microphone_device_name, "windows microphone");
    assert_eq!(
        live.hotkey.trigger,
        HostProfiles::windows().hotkeys.default_legacy_trigger
    );
    assert_eq!(
        live.host_extensions["hostRules"],
        json!([{"portable":true}])
    );
    assert_eq!(live.host_extensions["localRules"], "receiver local");
    assert_eq!(live.host_extensions["privateKey"], "receiver secret");
    let target = target.reopened();
    let again = target
        .store
        .export_scope(target.scope.clone())
        .await
        .unwrap();
    assert_eq!(
        step3_doc(
            again.documents.documents(),
            DocumentKind::DeviceProfile,
            "mac-device"
        ),
        &foreign
    );
    assert_eq!(
        step3_doc(
            again.documents.documents(),
            DocumentKind::DeviceProfile,
            "win-device"
        ),
        &receiver_profile
    );
    let disk: Value =
        serde_json::from_slice(&disk_document(&target._temp.0.join("preferences.json"))).unwrap();
    assert_eq!(disk["hostRules"], json!([{"portable":true}]));
}

async fn persist_pending_journal(
    fixture: &Fixture,
    revision: Revision,
    before: &DocumentSet,
    after: &DocumentSet,
    committed: bool,
) {
    let operation = uuid::Uuid::new_v4().to_string();
    let permit = fixture.store.inner.gate.try_exclusive().unwrap();
    let local_before = fixture.store.capture_local_rollback_state(&permit).unwrap();
    let journal = json!({
        "schemaVersion": 1, "scope": fixture.scope, "operationId": operation,
        "observedRevision": revision, "phase": if committed { "committed" } else { "prepared" },
        "before": before, "after": after, "localBefore": local_before,
    });
    let scope_id = state::scope_id(&fixture.scope).unwrap();
    permit
        .mark_restore_pending(&operation, &scope_id, &fixture.scope)
        .unwrap();
    let ciphertext = fixture
        .extensions
        .protector
        .seal(
            &fixture.scope,
            &operation,
            &serde_json::to_vec(&journal).unwrap(),
        )
        .unwrap();
    fixture
        .store
        .journal()
        .save(
            fixture.scope.clone(),
            SealedJournal {
                operation_id: operation.clone(),
                ciphertext,
            },
        )
        .await
        .unwrap();
    permit.mark_journal_ready(&operation, &scope_id).unwrap();
}

#[tokio::test]
async fn prepared_journal_rolls_back_and_committed_journal_replays_profile_extensions_after_restart(
) {
    for committed in [false, true] {
        let fixture = Fixture::with_profile(
            step3_profile(HostProfiles::windows()),
            "fixture-device",
            "windows",
        );
        fixture
            .repo
            .preferences
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert("hostRules".into(), json!({"before":true}));
                prefs
                    .host_extensions
                    .insert("localRules".into(), json!({"local":true}));
            })
            .unwrap();
        let captured = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut before = captured.documents.documents().clone();
        set_future_style_mode(&mut before, "before");
        let mut after = before.clone();
        set_future_style_mode(&mut after, "after");
        set_doc(
            &mut after,
            DocumentKind::Preferences,
            "hostRules",
            json!({"after":true}),
        );
        set_doc(
            &mut after,
            DocumentKind::Preferences,
            "themeMode",
            json!("dark"),
        );
        persist_pending_journal(
            &fixture,
            captured.documents.observed_revision(),
            &before,
            &after,
            committed,
        )
        .await;
        // Model a process dying with a partially installed native preferences file.
        let mut partial = serde_json::to_value(fixture.repo.preferences.get()).unwrap();
        partial["hostRules"] = json!({"partial":true});
        write_document(
            &fixture._temp.0.join("preferences.json"),
            &serde_json::to_vec(&partial).unwrap(),
        );
        let fixture = fixture.reopened();
        assert!(fixture.store.is_recovering());
        assert!(fixture
            .repo
            .preferences
            .update(|prefs| prefs.show_capsule = false)
            .is_err());
        fixture.store.recover_registered().await.unwrap();
        let live = fixture.repo.preferences.get();
        assert_eq!(
            live.host_extensions["hostRules"],
            if committed {
                json!({"after":true})
            } else {
                json!({"before":true})
            }
        );
        assert_eq!(live.host_extensions["localRules"], json!({"local":true}));
        let mode = if committed { "after" } else { "before" };
        assert_eq!(
            fixture.disk_preferences()["customStylePrompts"]["futureMode"],
            mode
        );
        assert_eq!(
            serde_json::to_value(live).unwrap()["themeMode"],
            if committed { "dark" } else { "system" }
        );
        assert_eq!(
            fixture.store.generation().unwrap().get(),
            captured.generation.get() + u64::from(committed)
        );
        assert!(!fixture.store.is_recovering());
        assert!(fixture
            .store
            .journal()
            .load(fixture.scope.clone())
            .await
            .unwrap()
            .is_none());
    }
}

#[tokio::test]
async fn journal_recovery_repairs_duplicate_roots_and_preserves_receiver_local_preferences() {
    let profile = step3_profile(HostProfiles::linux());
    for committed in [false, true] {
        let fixture = Fixture::with_profile(profile.clone(), "receiver", "linux");
        let captured = fixture.export().await;
        let before = captured.documents.documents();
        let mut after = before.clone();
        set_doc(
            &mut after,
            DocumentKind::Preferences,
            "themeMode",
            json!("dark"),
        );
        persist_pending_journal(
            &fixture,
            captured.documents.observed_revision(),
            before,
            &after,
            committed,
        )
        .await;

        let path = fixture._temp.0.join("preferences.json");
        let partial = br#"{"futureRules":"old","futureRules":"local","audioDsp":{"gainDb":7},"localRules":[1],"themeMode":"light"}"#;
        write_document(&path, partial);
        let fixture = fixture.reopened();
        assert!(fixture.store.is_recovering());
        assert!(fixture.repo.preferences.sync_snapshot_readonly().is_err());
        assert_eq!(disk_document(&path), partial.as_slice());
        fixture.store.recover_registered().await.unwrap();
        assert!(!fixture.store.is_recovering());
        assert!(fixture
            .store
            .journal()
            .load(fixture.scope.clone())
            .await
            .unwrap()
            .is_none());

        let bytes = disk_document(&path);
        crate::UserPreferences::decode_with_profile(&bytes, &profile).unwrap();
        let disk: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(disk["themeMode"], if committed { "dark" } else { "system" });
        assert_eq!(disk["futureRules"], "local");
        assert_eq!(disk["audioDsp"]["gainDb"], 7);
        assert_eq!(disk["localRules"], json!([1]));
        let reopened =
            crate::PreferencesStore::at_data_dir_with_profile(&fixture._temp.0, &profile).unwrap();
        for live in [fixture.repo.preferences.get(), reopened.get()] {
            assert_eq!(live.audio_dsp.gain_db, 7);
            assert_eq!(live.host_extensions["localRules"], json!([1]));
            assert!(!live.host_extensions.contains_key("futureRules"));
        }
        assert!(crate::fs_ops::read_dir(&fixture._temp.0)
            .unwrap()
            .all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("preferences.corrupt-")
            }));
    }
}

#[tokio::test]
async fn recovery_applies_the_durable_phase_under_the_upgraded_receiver_profile() {
    for committed in [false, true] {
        let profile = step3_profile(HostProfiles::windows());
        let fixture = Fixture::with_profile(profile.clone(), "receiver", "windows");
        fixture
            .repo
            .preferences
            .update(|prefs| {
                prefs
                    .host_extensions
                    .insert("hostRules".into(), json!("before"));
                prefs.audio_dsp.gain_db = -9;
            })
            .unwrap();
        let captured = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let mut before = captured.documents.documents().clone();
        let receiver = before
            .documents
            .iter_mut()
            .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "receiver")
            .unwrap();
        receiver.value["preferences"]["dictationReferenceKey"] = json!({"legacy": true});
        let mut foreign = receiver.clone();
        foreign.id = "foreign".into();
        foreign.value["device"]["id"] = json!("foreign");
        foreign.value["preferences"]["dictationReferenceKey"] = json!({"foreign": true});
        before.documents.push(foreign.clone());
        before.tombstones.push(Tombstone {
            kind: DocumentKind::Preferences,
            id: "privateKey".into(),
            deleted_at: "2026-11-30T00:00:00Z".into(),
            base_revision: Revision::new(0),
        });
        let mut after = before.clone();
        set_doc(
            &mut after,
            DocumentKind::Preferences,
            "hostRules",
            json!("after"),
        );
        set_doc(
            &mut after,
            DocumentKind::Preferences,
            "themeMode",
            json!("dark"),
        );
        persist_pending_journal(
            &fixture,
            captured.documents.observed_revision(),
            &before,
            &after,
            committed,
        )
        .await;

        let path = fixture._temp.0.join("preferences.json");
        let mut partial = serde_json::to_value(fixture.repo.preferences.get()).unwrap();
        partial["hostRules"] = json!("receiver local");
        partial["themeMode"] = json!("light");
        write_document(&path, &serde_json::to_vec(&partial).unwrap());
        let mut upgraded = profile;
        upgraded
            .preference_extensions
            .iter_mut()
            .find(|spec| spec.key == "hostRules")
            .unwrap()
            .syncable = false;
        let fixture = fixture.reopened_with_profile(upgraded);
        assert!(fixture.store.is_recovering());
        fixture.store.recover_registered().await.unwrap();
        assert!(!fixture.store.is_recovering());
        assert!(fixture
            .store
            .journal()
            .load(fixture.scope.clone())
            .await
            .unwrap()
            .is_none());
        let restored = fixture
            .store
            .export_scope(fixture.scope.clone())
            .await
            .unwrap();
        let set = restored.documents.documents();
        assert!(
            step3_doc(set, DocumentKind::DeviceProfile, "receiver").value["preferences"]
                .get("dictationReferenceKey")
                .is_none()
        );
        assert_eq!(
            step3_doc(set, DocumentKind::DeviceProfile, "foreign"),
            &foreign
        );
        assert!(set.tombstones.iter().all(|mark| mark.id != "privateKey"));
        assert!(set.documents.iter().all(|doc| doc.id != "hostRules"));
        let live = fixture.repo.preferences.get();
        assert_eq!(live.host_extensions["hostRules"], "receiver local");
        assert_eq!(live.audio_dsp.gain_db, -9);
        let disk: Value = serde_json::from_slice(&disk_document(&path)).unwrap();
        assert_eq!(disk["audioDsp"]["gainDb"], -9);
        assert_eq!(disk["hostRules"], "receiver local");
        assert_eq!(disk["themeMode"], if committed { "dark" } else { "system" });
        assert_eq!(
            serde_json::to_value(&live).unwrap()["themeMode"],
            disk["themeMode"]
        );
        assert_eq!(
            restored.generation.get(),
            captured.generation.get() + u64::from(committed)
        );
        fixture.repo.preferences.set(live).unwrap();
    }
}

#[tokio::test]
async fn retired_receiver_reference_is_removed_from_the_prepared_journal_but_foreign_reference_is_kept(
) {
    let fixture = Fixture::with_profile(HostProfiles::windows(), "fixture-device", "windows");
    let before = fixture
        .store
        .export_scope(fixture.scope.clone())
        .await
        .unwrap();
    let mut desired = before.documents.documents().clone();
    let receiver = desired
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == "fixture-device")
        .unwrap();
    receiver.value["preferences"]["dictationReferenceKey"] = json!({"retired":true});
    let mut foreign = receiver.clone();
    foreign.id = "foreign-device".into();
    foreign.value["device"]["id"] = json!("foreign-device");
    desired.documents.push(foreign.clone());
    fixture
        .credentials
        .failures
        .lock()
        .unwrap()
        .extend([true, true]);
    assert_eq!(
        fixture
            .store
            .restore_scope(validate(desired), fixture.context(&before))
            .await
            .unwrap_err(),
        DocumentError::RecoveryRequired
    );
    let sealed = fixture
        .store
        .journal()
        .load(fixture.scope.clone())
        .await
        .unwrap()
        .unwrap();
    let plaintext = fixture
        .extensions
        .protector
        .open(&fixture.scope, &sealed.operation_id, &sealed.ciphertext)
        .unwrap();
    let journal: Value = serde_json::from_slice(&plaintext).unwrap();
    let after: DocumentSet = serde_json::from_value(journal["after"].clone()).unwrap();
    assert!(
        step3_doc(&after, DocumentKind::DeviceProfile, "fixture-device").value["preferences"]
            .get("dictationReferenceKey")
            .is_none()
    );
    assert_eq!(
        step3_doc(&after, DocumentKind::DeviceProfile, "foreign-device"),
        &foreign
    );
    fixture.store.recover_registered().await.unwrap();
    assert!(!fixture.store.is_recovering());
}

/// Models Desktop/Android host credential stores whose reload/export (`migrate_channels`
/// -> `selected_provider`) recomputes `active` from `first_enabled_channel` by `(order, id)`.
#[derive(Clone)]
struct RecomputingHostCredentials {
    value: Arc<Mutex<SyncCredentials>>,
    bound_gate: Arc<Mutex<Option<Arc<SyncWriteGate>>>>,
    replace_calls: Arc<std::sync::atomic::AtomicUsize>,
    recompute_active: bool,
}

impl RecomputingHostCredentials {
    fn new(initial: SyncCredentials, recompute_active: bool) -> Self {
        Self {
            value: Arc::new(Mutex::new(initial)),
            bound_gate: Arc::new(Mutex::new(None)),
            replace_calls: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            recompute_active,
        }
    }

    fn projected(&self) -> SyncCredentials {
        let mut snapshot = self.value.lock().unwrap().clone();
        if !self.recompute_active {
            return snapshot;
        }
        for namespace in [SyncNamespace::Asr, SyncNamespace::Llm] {
            let summaries: Vec<crate::credentials::ChannelSummary> = snapshot
                .channels
                .iter()
                .filter(|ch| ch.namespace == namespace)
                .map(|ch| crate::credentials::ChannelSummary {
                    id: ch.id.clone(),
                    name: ch.name.clone(),
                    provider_type: ch.provider_type.clone(),
                    enabled: ch.enabled,
                    order: ch.order,
                    last_test: None,
                })
                .collect();
            let winner = crate::credentials::first_enabled_channel(&summaries)
                .map(|ch| ch.id.clone())
                .unwrap_or_default();
            for ch in snapshot
                .channels
                .iter_mut()
                .filter(|ch| ch.namespace == namespace)
            {
                ch.active = ch.enabled && ch.id == winner;
            }
        }
        snapshot
    }
}

impl CredentialStore for RecomputingHostCredentials {
    fn bind_sync_gate(&self, gate: Arc<SyncWriteGate>) -> Result<(), BackendError> {
        *self.bound_gate.lock().unwrap() = Some(gate);
        Ok(())
    }
    fn status(
        &self,
        _: crate::shared_types::UserPreferences,
    ) -> BoxFuture<'static, Result<crate::shared_types::CredentialsStatus, BackendError>> {
        unsupported()
    }
    fn read(
        &self,
        _: CredentialKey,
    ) -> BoxFuture<'static, Result<Option<SecretValue>, BackendError>> {
        unsupported()
    }
    fn write(
        &self,
        _: CredentialKey,
        _: SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported()
    }
    fn remove(&self, _: CredentialKey) -> BoxFuture<'static, Result<(), BackendError>> {
        unsupported()
    }
    fn export_sync_credentials_readonly(
        &self,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let value = self.projected();
        Box::pin(async move { Ok(value) })
    }
    fn export_sync_credentials(
        &self,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<SyncCredentials, BackendError>> {
        let valid = self
            .bound_gate
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|gate| permit.belongs_to(gate));
        let value = self.projected();
        Box::pin(async move {
            if !valid {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "unbound sync gate",
                ));
            }
            Ok(value)
        })
    }
    fn replace_sync_credentials(
        &self,
        value: SyncCredentials,
        permit: &ExclusivePermit,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let valid = self
            .bound_gate
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|gate| permit.belongs_to(gate));
        let this = self.clone();
        Box::pin(async move {
            if !valid {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "unbound sync gate",
                ));
            }
            this.replace_calls
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            *this.value.lock().unwrap() = value;
            Ok(())
        })
    }
}

fn channel_pair(
    id: &str,
    provider_type: &str,
    namespace: SyncNamespace,
    enabled: bool,
    order: u32,
    active: bool,
    accounts: BTreeMap<String, String>,
) -> (ChannelRecord, ProviderCredentialRecord) {
    (
        ChannelRecord {
            id: id.into(),
            namespace,
            provider_type: provider_type.into(),
            name: id.into(),
            enabled,
            order,
            active,
            configuration: BTreeMap::new(),
        },
        ProviderCredentialRecord {
            channel_id: id.into(),
            namespace,
            accounts,
        },
    )
}

#[tokio::test]
async fn issue_1521_windows_seeded_foundry_local_asr_yields_to_active_cloud_asr_and_verifies() {
    for cloud_order in [0_u32, 5_u32] {
        let temp = Temp::new();
        let profile = HostProfiles::windows();
        let gate = gate::open_for_data_dir(&temp.0).unwrap();
        let repo = BackendRepositories::open(&temp.0, &profile).unwrap();
        let (foundry_ch, foundry_cred) = channel_pair(
            "foundry-local-whisper",
            "foundry-local-whisper",
            SyncNamespace::Asr,
            true,
            0,
            true,
            BTreeMap::new(),
        );
        let credentials = RecomputingHostCredentials::new(
            SyncCredentials {
                channels: vec![foundry_ch],
                credentials: vec![foundry_cred],
            },
            true,
        );
        let extensions = Arc::new(Extensions {
            values: Mutex::new(BTreeMap::from([(
                "sync-ui-preferences".into(),
                ui_preferences("en", "medium"),
            )])),
            protector: Arc::new(CryptoJournalProtector::new(Arc::new(
                DerivedKey::from_secret_bytes(Zeroizing::new([41; 32])),
            ))),
            key_requested: AtomicBool::new(false),
            ui_revision: Mutex::new(Some(uuid::Uuid::new_v4().to_string())),
        });
        let device = SourceDevice {
            id: uuid::Uuid::new_v4().to_string(),
            os: "windows".into(),
            arch: "x86_64".into(),
            app_version: "2.0.3-Beta.4".into(),
        };
        let scope = SyncScope {
            service_origin: "https://sync.example.test".into(),
            owner_github_id: "42".into(),
            vault_id: uuid::Uuid::new_v4().to_string(),
            key_id: uuid::Uuid::new_v4().to_string(),
            device_id: device.id.clone(),
        };
        let store = CoreSyncStore::new(
            repo.clone(),
            Arc::new(credentials.clone()),
            temp.0.clone(),
            device.clone(),
            gate,
            extensions,
            Arc::new(crate::TokioTaskSpawner),
        )
        .unwrap();
        store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
        let effects = TestEffects::default();
        *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
        store.bind_runtime_effects(Arc::new(effects)).unwrap();

        let before = store.export_scope(scope.clone()).await.unwrap();
        // Remote snapshot from another PC/macOS with active Volcengine ASR (lexicographically
        // AFTER "foundry-local-whisper" and optionally at a higher order).
        let mut desired = before.documents.documents().clone();
        desired
            .documents
            .retain(|doc| !(doc.kind == DocumentKind::DeviceProfile && doc.id == device.id));
        set_doc(
            &mut desired,
            DocumentKind::Channels,
            "asr:volcengine",
            json!({
                "id": "volcengine",
                "namespace": "asr",
                "providerType": "volcengine",
                "name": "Volcengine",
                "enabled": true,
                "order": cloud_order,
                "active": true,
                "configuration": {}
            }),
        );
        set_doc(
            &mut desired,
            DocumentKind::ProviderCredentials,
            "asr:volcengine",
            json!({
                "channelId": "volcengine",
                "namespace": "asr",
                "accounts": {"volcengine.api_key": "fixture-secret-key"}
            }),
        );

        let context = RestoreContext {
            scope: scope.clone(),
            operation_id: uuid::Uuid::new_v4().to_string(),
            observed_revision: Revision::new(3),
            local_generation: before.generation,
            target_device: device.clone(),
        };
        let restored = store
            .restore_scope(validate(desired), context)
            .await
            .expect("Windows fresh install with seeded Foundry ASR must restore cloud ASR cleanly");

        let volc = step3_doc(
            restored.documents.documents(),
            DocumentKind::Channels,
            "asr:volcengine",
        );
        assert_eq!(volc.value["active"], true);
        assert_eq!(volc.value["order"], cloud_order);

        let win_profile = step3_doc(
            restored.documents.documents(),
            DocumentKind::DeviceProfile,
            &device.id,
        );
        let foundry = &win_profile.value["channels"][0];
        assert_eq!(foundry["id"], "foundry-local-whisper");
        assert_eq!(foundry["active"], false);
        assert_eq!(foundry["enabled"], true);
        assert!(foundry["order"].as_u64().unwrap() > u64::from(cloud_order));

        // Subsequent export remains 100% idempotent under host `first_enabled_channel` recomputation.
        let again = store.export_scope(scope).await.unwrap();
        assert_eq!(
            again.documents.documents().documents,
            restored.documents.documents().documents
        );
        assert_eq!(repo.preferences.get().active_asr_provider, "volcengine");
    }
}

#[tokio::test]
async fn issue_1519_interrupted_restore_verifies_local_before_or_after_before_rewriting() {
    for committed in [false, true] {
        let temp = Temp::new();
        let profile = HostProfiles::windows();
        let gate = gate::open_for_data_dir(&temp.0).unwrap();
        let repo = BackendRepositories::open(&temp.0, &profile).unwrap();
        let credentials = RecomputingHostCredentials::new(
            SyncCredentials {
                channels: vec![],
                credentials: vec![],
            },
            true,
        );
        let extensions = Arc::new(Extensions {
            values: Mutex::new(BTreeMap::from([(
                "sync-ui-preferences".into(),
                ui_preferences("en", "medium"),
            )])),
            protector: Arc::new(CryptoJournalProtector::new(Arc::new(
                DerivedKey::from_secret_bytes(Zeroizing::new([43; 32])),
            ))),
            key_requested: AtomicBool::new(false),
            ui_revision: Mutex::new(Some(uuid::Uuid::new_v4().to_string())),
        });
        let device = SourceDevice {
            id: uuid::Uuid::new_v4().to_string(),
            os: "windows".into(),
            arch: "x86_64".into(),
            app_version: "2.0.3-Beta.4".into(),
        };
        let scope = SyncScope {
            service_origin: "https://sync.example.test".into(),
            owner_github_id: "42".into(),
            vault_id: uuid::Uuid::new_v4().to_string(),
            key_id: uuid::Uuid::new_v4().to_string(),
            device_id: device.id.clone(),
        };
        let store = CoreSyncStore::new(
            repo.clone(),
            Arc::new(credentials.clone()),
            temp.0.clone(),
            device.clone(),
            gate,
            extensions.clone(),
            Arc::new(crate::TokioTaskSpawner),
        )
        .unwrap();
        store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
        let effects = TestEffects::default();
        *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
        store
            .bind_runtime_effects(Arc::new(effects.clone()))
            .unwrap();

        let captured = store.export_scope(scope.clone()).await.unwrap();
        let before = captured.documents.documents().clone();
        let mut after = before.clone();
        if committed {
            // Simulate a crash after `after` was already durably applied & journal marked Committed,
            // leaving only `finish_restore` + journal cleanup pending.
            after = before.clone();
        } else {
            set_doc(
                &mut after,
                DocumentKind::Preferences,
                "themeMode",
                json!("dark"),
            );
        }

        let op = uuid::Uuid::new_v4().to_string();
        let permit = store.inner.gate.try_exclusive().unwrap();
        let local_before = store.capture_local_rollback_state(&permit).unwrap();
        let journal = json!({
            "schemaVersion": 1,
            "scope": scope,
            "operationId": op,
            "observedRevision": captured.documents.observed_revision(),
            "phase": if committed { "committed" } else { "prepared" },
            "before": before,
            "after": after,
            "localBefore": local_before,
        });
        let scope_id = state::scope_id(&scope).unwrap();
        permit.mark_restore_pending(&op, &scope_id, &scope).unwrap();
        let ciphertext = extensions
            .protector
            .seal(&scope, &op, &serde_json::to_vec(&journal).unwrap())
            .unwrap();
        store
            .journal()
            .save(
                scope.clone(),
                SealedJournal {
                    operation_id: op.clone(),
                    ciphertext,
                },
            )
            .await
            .unwrap();
        permit.mark_journal_ready(&op, &scope_id).unwrap();
        drop(permit);

        assert_eq!(
            credentials
                .replace_calls
                .load(std::sync::atomic::Ordering::Acquire),
            0
        );
        // Recovery verifies local state already matches target and completes with reload ONLY
        // (zero redundant destructive credential/repository rewrites).
        store.recover_registered().await.unwrap();
        assert_eq!(
            credentials
                .replace_calls
                .load(std::sync::atomic::Ordering::Acquire),
            0,
            "matching local image must settle via verification + reload without destructive rewrite"
        );
        assert_eq!(effects.targets.lock().unwrap().len(), 1);
        assert!(!store.is_recovering());
        assert!(store.journal().load(scope).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn issue_1519_legacy_unaligned_foundry_journal_recovers_cleanly_after_upgrade() {
    let temp = Temp::new();
    let profile = HostProfiles::windows();
    let gate = gate::open_for_data_dir(&temp.0).unwrap();
    let repo = BackendRepositories::open(&temp.0, &profile).unwrap();
    let (foundry_ch, foundry_cred) = channel_pair(
        "foundry-local-whisper",
        "foundry-local-whisper",
        SyncNamespace::Asr,
        true,
        0,
        true,
        BTreeMap::new(),
    );
    let credentials = RecomputingHostCredentials::new(
        SyncCredentials {
            channels: vec![foundry_ch],
            credentials: vec![foundry_cred],
        },
        true,
    );
    let extensions = Arc::new(Extensions {
        values: Mutex::new(BTreeMap::from([(
            "sync-ui-preferences".into(),
            ui_preferences("en", "medium"),
        )])),
        protector: Arc::new(CryptoJournalProtector::new(Arc::new(
            DerivedKey::from_secret_bytes(Zeroizing::new([45; 32])),
        ))),
        key_requested: AtomicBool::new(false),
        ui_revision: Mutex::new(Some(uuid::Uuid::new_v4().to_string())),
    });
    let device = SourceDevice {
        id: uuid::Uuid::new_v4().to_string(),
        os: "windows".into(),
        arch: "x86_64".into(),
        app_version: "2.0.3-Beta.4".into(),
    };
    let scope = SyncScope {
        service_origin: "https://sync.example.test".into(),
        owner_github_id: "42".into(),
        vault_id: uuid::Uuid::new_v4().to_string(),
        key_id: uuid::Uuid::new_v4().to_string(),
        device_id: device.id.clone(),
    };
    let store = CoreSyncStore::new(
        repo.clone(),
        Arc::new(credentials),
        temp.0.clone(),
        device.clone(),
        gate,
        extensions.clone(),
        Arc::new(crate::TokioTaskSpawner),
    )
    .unwrap();
    store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
    let effects = TestEffects::default();
    *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
    store.bind_runtime_effects(Arc::new(effects)).unwrap();

    let captured = store.export_scope(scope.clone()).await.unwrap();
    let before = captured.documents.documents().clone();
    // Simulate a Beta.4 committed journal where `after` has `volcengine` active at order 0
    // AND `foundry-local-whisper` enabled at order 0 (active: false), which previously looped forever.
    let mut after = before.clone();
    set_doc(
        &mut after,
        DocumentKind::Channels,
        "asr:volcengine",
        json!({
            "id": "volcengine",
            "namespace": "asr",
            "providerType": "volcengine",
            "name": "Volcengine",
            "enabled": true,
            "order": 0,
            "active": true,
            "configuration": {}
        }),
    );
    set_doc(
        &mut after,
        DocumentKind::ProviderCredentials,
        "asr:volcengine",
        json!({
            "channelId": "volcengine",
            "namespace": "asr",
            "accounts": {"volcengine.api_key": "fixture-secret-key"}
        }),
    );
    let dev_profile = after
        .documents
        .iter_mut()
        .find(|doc| doc.kind == DocumentKind::DeviceProfile && doc.id == device.id)
        .unwrap();
    dev_profile.value["channels"][0]["active"] = json!(false);
    dev_profile.value["channels"][0]["order"] = json!(0);

    let op = uuid::Uuid::new_v4().to_string();
    let permit = store.inner.gate.try_exclusive().unwrap();
    let local_before = store.capture_local_rollback_state(&permit).unwrap();
    let journal = json!({
        "schemaVersion": 1,
        "scope": scope,
        "operationId": op,
        "observedRevision": captured.documents.observed_revision(),
        "phase": "committed",
        "before": before,
        "after": after,
        "localBefore": local_before,
    });
    let scope_id = state::scope_id(&scope).unwrap();
    permit.mark_restore_pending(&op, &scope_id, &scope).unwrap();
    let ciphertext = extensions
        .protector
        .seal(&scope, &op, &serde_json::to_vec(&journal).unwrap())
        .unwrap();
    store
        .journal()
        .save(
            scope.clone(),
            SealedJournal {
                operation_id: op.clone(),
                ciphertext,
            },
        )
        .await
        .unwrap();
    permit.mark_journal_ready(&op, &scope_id).unwrap();
    drop(permit);

    store
        .recover_registered()
        .await
        .expect("upgraded recovery must align legacy unaligned Foundry channel order");
    assert!(!store.is_recovering());
    assert_eq!(repo.preferences.get().active_asr_provider, "volcengine");
}

#[tokio::test]
async fn interrupted_restore_quarantine_preserves_evidence_and_all_new_local_edits() {
    let fixture = Fixture::new();
    // Add an initial history row with local audio marker before the interrupted restore.
    let pre_id = uuid::Uuid::new_v4().to_string();
    let pre_row: crate::types::DictationSession = serde_json::from_value(json!({
        "id": pre_id,
        "createdAt": "2026-12-25T00:00:00Z",
        "rawTranscript": "pre-restore",
        "finalText": "pre-restore",
        "mode": "raw",
        "insertStatus": "inserted",
        "hasAudioRecording": true
    }))
    .unwrap();
    fixture
        .repo
        .history
        .append_with_retention(pre_row, 0, None)
        .unwrap();

    let captured = fixture.export().await;
    let before = captured.documents.documents().clone();
    let mut after = before.clone();
    set_doc(
        &mut after,
        DocumentKind::Preferences,
        "themeMode",
        json!("dark"),
    );
    persist_pending_journal(
        &fixture,
        captured.documents.observed_revision(),
        &before,
        &after,
        false,
    )
    .await;

    // Simulate a locked/mismatched wrapping key preventing immediate automatic recovery.
    let locked_extensions = Arc::new(Extensions {
        values: Mutex::new(fixture.extensions.values.lock().unwrap().clone()),
        protector: Arc::new(CryptoJournalProtector::new(Arc::new(
            DerivedKey::from_secret_bytes(Zeroizing::new([99; 32])),
        ))),
        key_requested: AtomicBool::new(false),
        ui_revision: Mutex::new(fixture.extensions.ui_revision.lock().unwrap().clone()),
    });
    let locked_store = CoreSyncStore::new(
        fixture.repo.clone(),
        Arc::new(fixture.credentials.clone()),
        fixture._temp.0.clone(),
        fixture.store.device(),
        fixture.store.inner.gate.clone(),
        locked_extensions,
        Arc::new(crate::TokioTaskSpawner),
    )
    .unwrap();
    locked_store
        .bind_runtime_idle_probe(Arc::new(|| true))
        .unwrap();
    locked_store
        .bind_runtime_effects(Arc::new(fixture.effects.clone()))
        .unwrap();

    // Recovery fails closed without deleting journal or clearing fence.
    assert_eq!(
        locked_store.recover_registered().await.unwrap_err(),
        DocumentError::Locked
    );
    let report = locked_store.recovery_report().unwrap();
    assert_eq!(report.kind, LocalRecoveryKind::PendingRestore);
    assert!(report.sync_fenced);
    assert!(!report.local_runtime_available);
    assert!(report.can_retry_recovery);
    assert!(report.can_quarantine);

    // Quarantine preserves the journal, generation.json, scope.json, manifest.json, and local snapshot,
    // immediately unblocking runtime & local editing while keeping cloud sync fenced.
    let q_record = locked_store.quarantine_uncertain_recovery().await.unwrap();
    assert!(q_record.preserved_journal && q_record.can_inspect_journal);
    assert!(q_record.preserved_local_snapshot);
    let q_dir = fixture
        ._temp
        .0
        .join("encrypted-sync/quarantine")
        .join(&q_record.quarantine_id);
    assert!(q_dir.join("manifest.json").is_file());
    assert!(q_dir.join("generation.json").is_file());
    assert!(q_dir.join("scope.json").is_file());
    assert!(q_dir.join("local-snapshot").is_dir());
    assert!(fixture
        .store
        .journal()
        .load(fixture.scope.clone())
        .await
        .unwrap()
        .is_none());

    let post_q_report = locked_store.recovery_report().unwrap();
    assert_eq!(post_q_report.kind, LocalRecoveryKind::Quarantined);
    assert!(post_q_report.sync_fenced);
    assert!(post_q_report.local_runtime_available);
    assert!(post_q_report.local_editing_available);
    assert!(post_q_report.can_accept_quarantined_local);
    assert_eq!(
        locked_store.generation().unwrap_err(),
        DocumentError::RecoveryRequired
    );
    // Automatic recover_registered must NEVER silently clear a quarantined fence.
    assert_eq!(
        locked_store.recover_registered().await.unwrap_err(),
        DocumentError::RecoveryRequired
    );

    // Local editing AND new dictation history now succeed immediately!
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.theme_mode = crate::shared_types::ThemeMode::Light)
        .unwrap();
    let post_q_history_id = uuid::Uuid::new_v4().to_string();
    let post_q_row: crate::types::DictationSession = serde_json::from_value(json!({
        "id": post_q_history_id,
        "createdAt": "2026-12-25T01:00:00Z",
        "rawTranscript": "dictated-after-quarantine",
        "finalText": "dictated-after-quarantine",
        "mode": "raw",
        "insertStatus": "inserted",
        "hasAudioRecording": true
    }))
    .unwrap();
    fixture
        .repo
        .history
        .append_with_retention(post_q_row, 0, None)
        .unwrap();

    // Once the key is unlocked, inspection remains read-only even when local edits diverge.
    let summary = fixture
        .store
        .inspect_quarantined_recovery(&q_record.quarantine_id)
        .await
        .unwrap();
    assert!(summary.journal_available);
    assert!(!summary.durable_phase_committed);
    assert_eq!(summary.local_match, CandidateImageMatch::Diverged);

    let stale = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        fixture
            .store
            .reconcile_quarantined_local_state(&stale)
            .await,
        Err(DocumentError::StalePreview)
    );
    assert!(fixture.store.is_recovering());
    fixture
        .store
        .reconcile_quarantined_local_state(&q_record.quarantine_id)
        .await
        .unwrap();
    assert_eq!(
        fixture
            .store
            .reconcile_quarantined_local_state(&q_record.quarantine_id)
            .await,
        Err(DocumentError::StalePreview)
    );
    assert_eq!(
        fixture
            .store
            .inspect_quarantined_recovery(&q_record.quarantine_id)
            .await
            .unwrap_err(),
        DocumentError::StalePreview
    );
    assert_eq!(
        fixture.repo.preferences.get().theme_mode,
        crate::shared_types::ThemeMode::Light
    );
    let history = fixture.repo.history.list().unwrap();
    assert!(
        history
            .iter()
            .any(|row| row.id == post_q_history_id && row.has_audio_recording == Some(true)),
        "accepting local state must never overwrite dictation history added after quarantine"
    );
    assert!(
        history
            .iter()
            .any(|row| row.id == pre_id && row.has_audio_recording == Some(true)),
        "pre-restore history audio marker must remain intact"
    );
    // Quarantine evidence remains preserved on disk and sync fence is cleanly lifted.
    assert!(q_dir.join("manifest.json").is_file());
    assert!(!fixture.store.is_recovering());
    assert!(fixture.store.generation().unwrap() > captured.generation);
}

#[tokio::test]
async fn missing_device_id_over_ciphertext_starts_fenced_and_quarantines_without_losing_data() {
    let temp = Temp::new();
    let sync_root = temp.0.join("encrypted-sync");
    let protected = sync_root.join("protected");
    crate::fs_ops::create_dir_all(&protected).unwrap();
    crate::fs_ops::write(protected.join("orphan.enc"), b"existing-ciphertext").unwrap();

    let repo = BackendRepositories::open(&temp.0, &crate::PlatformProfile::portable()).unwrap();
    let credentials = TestCredentials {
        value: Arc::new(Mutex::new(SyncCredentials {
            channels: vec![],
            credentials: vec![],
        })),
        failures: Arc::new(Mutex::new(VecDeque::new())),
        read_barrier: Arc::new(Mutex::new(None)),
        bound_gate: Arc::new(Mutex::new(None)),
    };
    let store = crate::local_store::build_local_store(
        &temp.0,
        repo.clone(),
        Arc::new(credentials),
        "2.0.3-test".into(),
        Arc::new(crate::TokioTaskSpawner),
    )
    .expect("missing device-id over ciphertext must open fenced instead of crashing startup");
    store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
    let effects = TestEffects::default();
    *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
    store.bind_runtime_effects(Arc::new(effects)).unwrap();

    // Never fabricates a device-id over existing ciphertext!
    assert!(!sync_root.join("device-id").exists());
    assert!(protected.join("orphan.enc").is_file());
    let report = store.recovery_report().unwrap();
    assert_eq!(report.kind, LocalRecoveryKind::IdentityUnavailable);
    assert!(report.sync_fenced);
    assert!(report.local_runtime_available);
    assert!(report.local_editing_available);
    assert_eq!(
        store.generation().unwrap_err(),
        DocumentError::RecoveryRequired
    );
    assert_eq!(
        store.recover_registered().await.unwrap_err(),
        DocumentError::RecoveryRequired
    );

    // Local editing works immediately while sync stays fenced.
    repo.preferences
        .update(|prefs| prefs.theme_mode = crate::shared_types::ThemeMode::Dark)
        .unwrap();

    // Quarantine moves orphan ciphertext into quarantine/<id>/protected/ before minting fresh device-id.
    let record = store.quarantine_uncertain_recovery().await.unwrap();
    assert!(record.preserved_protected_cache);
    assert!(sync_root
        .join("quarantine")
        .join(&record.quarantine_id)
        .join("protected/orphan.enc")
        .is_file());
    let new_device_id = crate::fs_ops::read_to_string(sync_root.join("device-id")).unwrap();
    assert_eq!(new_device_id, store.device().id);
    assert!(crate::local_documents::uuid_v4(&new_device_id).is_ok());

    // Sync stays fenced (Quarantined) until explicit reconciliation.
    assert!(store.is_recovering());
    store
        .reconcile_quarantined_local_state(&record.quarantine_id)
        .await
        .unwrap();
    assert!(!store.is_recovering());
    assert_eq!(
        repo.preferences.get().theme_mode,
        crate::shared_types::ThemeMode::Dark
    );
}

#[tokio::test]
async fn missing_device_id_over_nested_ciphertext_never_fabricates_identity_and_quarantines_cleanly(
) {
    let temp = Temp::new();
    let sync_root = temp.0.join("encrypted-sync");
    let nested_cache_dir = sync_root.join("protected/nested");
    crate::fs_ops::create_dir_all(&nested_cache_dir).unwrap();
    let nested_cache_file = nested_cache_dir.join("local-state.enc");
    crate::fs_ops::write(&nested_cache_file, b"protected-ciphertext").unwrap();

    let repo = BackendRepositories::open(&temp.0, &crate::PlatformProfile::portable()).unwrap();
    let credentials = TestCredentials {
        value: Arc::new(Mutex::new(SyncCredentials {
            channels: vec![],
            credentials: vec![],
        })),
        failures: Arc::new(Mutex::new(VecDeque::new())),
        read_barrier: Arc::new(Mutex::new(None)),
        bound_gate: Arc::new(Mutex::new(None)),
    };
    let store = crate::local_store::build_local_store(
        &temp.0,
        repo.clone(),
        Arc::new(credentials),
        "2.0.3-test".into(),
        Arc::new(crate::TokioTaskSpawner),
    )
    .expect("missing device-id over protected/nested/*.enc must open fenced");
    store.bind_runtime_idle_probe(Arc::new(|| true)).unwrap();
    let effects = TestEffects::default();
    *effects.gate.lock().unwrap() = Some(Arc::downgrade(&store.inner.gate));
    store.bind_runtime_effects(Arc::new(effects)).unwrap();

    // Missing device-id with ONLY protected/nested/*.enc must never create device-id.
    assert!(!sync_root.join("device-id").exists());
    assert!(nested_cache_file.is_file());
    let report = store.recovery_report().unwrap();
    assert_eq!(report.kind, LocalRecoveryKind::IdentityUnavailable);
    assert!(report.sync_fenced);
    assert!(report.local_runtime_available);
    assert!(report.local_editing_available);
    assert_eq!(
        store.generation().unwrap_err(),
        DocumentError::RecoveryRequired
    );

    // Local editing works while fenced; quarantine preserves protected/nested/*.enc verbatim.
    repo.preferences
        .update(|prefs| prefs.theme_mode = crate::shared_types::ThemeMode::Light)
        .unwrap();
    let record = store.quarantine_uncertain_recovery().await.unwrap();
    assert!(record.preserved_protected_cache);
    let quarantined_nested = sync_root
        .join("quarantine")
        .join(&record.quarantine_id)
        .join("protected/nested/local-state.enc");
    assert_eq!(
        crate::fs_ops::read(&quarantined_nested).unwrap(),
        b"protected-ciphertext"
    );
    let fresh_id = crate::fs_ops::read_to_string(sync_root.join("device-id")).unwrap();
    assert_eq!(fresh_id, store.device().id);
    assert!(crate::local_documents::uuid_v4(&fresh_id).is_ok());

    store
        .reconcile_quarantined_local_state(&record.quarantine_id)
        .await
        .unwrap();
    assert!(!store.is_recovering());
    assert_eq!(
        repo.preferences.get().theme_mode,
        crate::shared_types::ThemeMode::Light
    );
}

#[tokio::test]
async fn core_only_replays_its_original_selection_without_opening_the_provider_vault() {
    let mut fixture = Fixture::new();
    let selection = NativeSelection {
        history: false,
        credentials: false,
    };
    fixture.scope = fixture.store.projection_scope(selection);
    fixture
        .repo
        .preferences
        .update(|prefs| prefs.active_llm_provider = "local-only".into())
        .unwrap();
    let row: crate::types::DictationSession = serde_json::from_value(json!({
        "id":"private-session","createdAt":"2026-09-26T00:00:00Z","rawTranscript":"fixture",
        "finalText":"fixture","mode":"raw","insertStatus":"inserted","hasAudioRecording":true
    }))
    .unwrap();
    fixture
        .repo
        .history
        .append_with_retention(row, 0, None)
        .unwrap();
    // A detached provider fixture rejects reads (including read-only captures) and writes.
    fixture.credentials.bound_gate.lock().unwrap().take();
    let before = fixture.export().await;
    assert!(before
        .documents
        .documents()
        .documents
        .iter()
        .all(|doc| selection.permits(doc.kind)));
    assert!(fixture
        .store
        .export_scope(fixture.store.local_bundle_scope())
        .await
        .is_err());
    let mut desired = before.documents.documents().clone();
    let previous = fixture.repo.preferences.get().show_capsule;
    set_doc(
        &mut desired,
        DocumentKind::Preferences,
        "showCapsule",
        json!(!previous),
    );
    fixture
        .effects
        .failures
        .lock()
        .unwrap()
        .extend([true, true]);
    let outcome = fixture
        .store
        .restore_scope(validate(desired.clone()), fixture.context(&before))
        .await;
    assert_eq!(outcome.unwrap_err(), DocumentError::RecoveryRequired);

    fixture = fixture.reopened();
    fixture.credentials.bound_gate.lock().unwrap().take();
    fixture.store.recover_registered().await.unwrap();
    assert_eq!(fixture.repo.preferences.get().show_capsule, previous);
    let current = fixture.export().await;
    fixture
        .store
        .restore_scope(validate(desired), fixture.context(&current))
        .await
        .unwrap();
    let prefs = fixture.repo.preferences.get();
    assert_eq!(prefs.show_capsule, !previous);
    assert_eq!(prefs.active_llm_provider, "local-only");
    let retained = fixture.repo.history.list().unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].id, "private-session");
    assert_eq!(retained[0].has_audio_recording, Some(true));
}
