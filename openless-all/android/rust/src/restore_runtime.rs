//! Journal-fenced Android runtime convergence; never starts a recorder or grants permissions.
use futures_util::future::BoxFuture;
use openless_core::{BackendError, BackendErrorCode, ModelStore, OpenLessBackend, UserPreferences};
use std::{path::PathBuf, sync::{Arc, Weak}};

pub struct AndroidRestoreEffects {
    backend: Weak<OpenLessBackend>,
    models: Arc<ModelStore>,
    data: PathBuf,
}
impl AndroidRestoreEffects {
    pub fn new(backend: &Arc<OpenLessBackend>, models: Arc<ModelStore>, data: PathBuf) -> Self {
        Self { backend: Arc::downgrade(backend), models, data }
    }
}
impl openless_core::config::RestoreRuntimeEffects for AndroidRestoreEffects {
    fn apply_target(&self, target: UserPreferences) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend=self.backend.clone();
        let expected_root=crate::asr::models_root(&self.data,Some(&target.local_asr_models_base_dir));
        let current_root=self.models.models_root_dir();
        Box::pin(async move {
            let backend=backend.upgrade().ok_or_else(|| BackendError::new(BackendErrorCode::Platform,"restore_android_host_unavailable"))?;
            // Relocating downloaded model files is a separate operation, not a
            // hidden side effect of cloud restore. Fail closed so Core rolls back.
            if expected_root != current_root {
                return Err(BackendError::new(BackendErrorCode::Platform,"restore_android_model_root_requires_explicit_migration"));
            }
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            backend.reset_restored_runtime_preferences();
            // Kotlin settings/IME read the committed SQLite preferences directly.
            // Reconcile the visible overlay from those settings, honoring existing
            // permissions and foreground state. No microphone/permission request.
            #[cfg(target_os="android")]
            crate::context::emit("android:restore-target", "{}")
                .map_err(|_|BackendError::new(BackendErrorCode::Platform,"restore_android_ui_unavailable"))?;
            log::info!(target:"openless_sync_restore","stage=runtime_effects domain=HostRuntime field=restoreEffects outcome=applied");
            Ok(())
        })
    }
}
