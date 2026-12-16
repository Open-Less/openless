//! Journal-fenced reconciliation of Host state after restore.
use super::*;
use futures_util::future::BoxFuture;
use openless_core::{BackendError, BackendErrorCode};
use std::sync::Weak;

struct RestoreHost {
    coordinator: Weak<Inner>,
}

fn failure(reason: &'static str) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, reason)
}

impl openless_core::config::RestoreRuntimeEffects for RestoreHost {
    fn apply_target(
        &self,
        target: crate::types::UserPreferences,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let weak = self.coordinator.clone();
        Box::pin(async move {
            let inner = weak
                .upgrade()
                .ok_or_else(|| failure("restore_host_unavailable"))?;
            openless_core::reject_hotkey_collisions(
                &target,
                &crate::build_identity::platform_profile(),
            )
            .map_err(|_| failure("restore_hotkey_conflict"))?;
            if crate::shortcut_binding::binding_requires_mouse_hook(&target.dictation_hotkey) {
                crate::shortcut_binding::validate_binding(&target.dictation_hotkey)
                    .map_err(|_| failure("restore_mouse_hotkey_unsupported"))?;
            }
            let coord = Coordinator {
                inner: Arc::clone(&inner),
            };
            let work_target = target.clone();
            let work_inner = Arc::clone(&inner);
            inner
                .host
                .spawn_blocking(move || {
                    let coord = Coordinator { inner: work_inner };
                    let _host_guard = coord.lock_settings_host();
                    crate::net::set_use_system_proxy(work_target.use_system_proxy);
                    coord
                        .inner
                        .host
                        .cache_capsule_style(work_target.capsule_style);
                    Ok::<_, BackendError>(())
                })
                .await
                .map_err(|_| failure("restore_host_task_interrupted"))??;

            match target.android_overlay_trigger.normalized() {
                crate::types::AndroidOverlayTrigger::Always => {
                    crate::android::replace_android_overlay()
                }
                crate::types::AndroidOverlayTrigger::Background
                | crate::types::AndroidOverlayTrigger::Keyboard
                | crate::types::AndroidOverlayTrigger::Never => {
                    crate::android::hide_android_overlay()
                }
            }
            .map_err(|_| failure("restore_android_overlay_failed"))?;

            reconcile_remote_input(
                inner.backend.services().remote_input.as_ref(),
                target.remote_input_enabled,
                target.remote_input_port,
            )
            .await?;
            let (send, receive) = tokio::sync::oneshot::channel();
            inner
                .host
                .run_on_main_thread(move || {
                    let _ = send.send(());
                })
                .map_err(|_| failure("restore_main_thread_unavailable"))?;
            receive
                .await
                .map_err(|_| failure("restore_main_thread_interrupted"))?;
            coord.backend().reset_restored_runtime_preferences();
            Ok(())
        })
    }
}

async fn reconcile_remote_input(
    remote: &dyn openless_core::domains::RemoteInputApi,
    enabled: bool,
    port: u16,
) -> Result<(), BackendError> {
    match remote.status() {
        Ok(status) => {
            if status.enabled != enabled || status.port != port || (enabled && !status.running) {
                remote
                    .configure(openless_core::RemoteInputConfig { enabled, port })
                    .await
                    .map_err(|_| failure("restore_remote_input_failed"))?;
            }
        }
        Err(error) if error.code == BackendErrorCode::Unsupported && !enabled => {}
        Err(_) => return Err(failure("restore_remote_input_unavailable")),
    }
    Ok(())
}

impl Coordinator {
    pub fn bind_restore_runtime_effects(&self) -> Result<(), BackendError> {
        if self.startup_error().is_some() {
            return Ok(());
        }
        if !self.inner.host.is_bound() {
            return Err(failure("restore_host_not_bound"));
        }
        {
            let host = crate::android::local_migration::AndroidMigrationHost::new(
                self.inner.backend.ensure_runtime_ready().is_err(),
            )
            .map_err(|_| failure("restore_android_state_unavailable"))?;
            self.inner
                .backend
                .bind_android_migration_state(Arc::new(host))?;
        }
        self.inner
            .backend
            .bind_restore_runtime_effects(Arc::new(RestoreHost {
                coordinator: Arc::downgrade(&self.inner),
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::domains::RemoteInputApi;

    fn remote() -> (
        openless_core::RemoteInputService,
        Arc<openless_core::testing::RecordingRemoteInputRuntime>,
    ) {
        let runtime = Arc::new(openless_core::testing::RecordingRemoteInputRuntime::default());
        let service = openless_core::RemoteInputService::new(runtime.clone(), 8443, "en").unwrap();
        let publisher_owner = openless_core::OpenLessBackend::blocked_startup(
            openless_core::BackendConfig::for_profile(
                crate::build_identity::platform_profile().with_capabilities(Default::default()),
            ),
            failure("fixture has no external adapters"),
        );
        service.bind_event_publisher(publisher_owner.event_publisher());
        (service, runtime)
    }

    #[tokio::test]
    async fn restore_host_running_remote_port_and_rollback_reach_the_listener() {
        let (remote, runtime) = remote();
        remote
            .configure(openless_core::RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        reconcile_remote_input(&remote, true, 9443).await.unwrap();
        assert!(remote.status().unwrap().running);
        assert_eq!(remote.status().unwrap().port, 9443);
        assert_eq!(runtime.server_start_count(), 2);
        assert_eq!(runtime.server_stop_count(), 1);
        reconcile_remote_input(&remote, true, 8443).await.unwrap();
        assert!(remote.status().unwrap().running);
        assert_eq!(remote.status().unwrap().port, 8443);
        assert_eq!(runtime.server_start_count(), 3);
        assert_eq!(runtime.server_stop_count(), 2);
    }

    #[tokio::test]
    async fn restore_host_invalid_remote_target_is_an_error_and_disabled_capability_is_explicit() {
        let (remote, runtime) = remote();
        remote
            .configure(openless_core::RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();
        assert!(reconcile_remote_input(&remote, true, 0).await.is_err());
        assert_eq!(remote.status().unwrap().port, 8443);
        assert_eq!(runtime.server_stop_count(), 0);
        let unsupported = openless_core::domains::UnsupportedDomainServices;
        reconcile_remote_input(&unsupported, false, 8443)
            .await
            .unwrap();
        assert!(reconcile_remote_input(&unsupported, true, 8443)
            .await
            .is_err());
    }
}
