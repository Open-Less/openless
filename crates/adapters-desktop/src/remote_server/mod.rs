pub mod browser;
pub mod transport;

use openless_core::{domains::RemoteInputApi, BackendError, BackendErrorCode, RemoteInputConfig};

/// Reconciles the live remote-input listener inside a journalled restore
/// transaction so port-binding failures propagate and trigger rollback.
pub async fn reconcile_remote_input(
    remote: &dyn RemoteInputApi,
    enabled: bool,
    port: u16,
) -> Result<(), BackendError> {
    match remote.status() {
        Ok(status) => {
            if status.enabled != enabled || status.port != port || status.running != enabled {
                remote
                    .configure(RemoteInputConfig { enabled, port })
                    .await
                    .map_err(|error| {
                        BackendError::new(
                            BackendErrorCode::Platform,
                            format!("restore_remote_input_failed: {}", error.message),
                        )
                    })?;
            }
        }
        Err(error) if error.code == BackendErrorCode::Unsupported && !enabled => {}
        Err(_) => {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                "restore_remote_input_unavailable",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::BoxFuture;
    use openless_core::{
        domains::UnsupportedDomainServices, testing::RecordingRemoteInputRuntime, BackendConfig,
        OpenLessBackend, PlatformProfile, RemoteInputRuntimeAdapter, RemoteInputServerBinding,
        RemoteInputServerConfig, RemoteInputService, SessionId,
    };
    use std::sync::Arc;

    struct RejectingPortRuntime {
        inner: Arc<RecordingRemoteInputRuntime>,
        occupied_port: u16,
    }

    impl RemoteInputRuntimeAdapter for RejectingPortRuntime {
        fn load_paired_browsers(
            &self,
        ) -> BoxFuture<'static, Result<Vec<openless_core::domains::PairedBrowser>, BackendError>>
        {
            self.inner.load_paired_browsers()
        }

        fn save_paired_browsers(
            &self,
            devices: Vec<openless_core::domains::PairedBrowser>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.inner.save_paired_browsers(devices)
        }

        fn start_server(
            &self,
            config: RemoteInputServerConfig,
        ) -> BoxFuture<'static, Result<RemoteInputServerBinding, BackendError>> {
            if config.port == self.occupied_port {
                return Box::pin(async move {
                    Err(BackendError::new(
                        BackendErrorCode::Platform,
                        format!("port {} already in use", config.port),
                    ))
                });
            }
            self.inner.start_server(config)
        }

        fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
            self.inner.stop_server()
        }

        fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
            self.inner.list_local_ips()
        }

        fn start_audio_session(
            &self,
            insert_text: bool,
        ) -> BoxFuture<'static, Result<SessionId, BackendError>> {
            self.inner.start_audio_session(insert_text)
        }

        fn feed_audio(
            &self,
            session_id: SessionId,
            pcm_s16le: Vec<u8>,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.inner.feed_audio(session_id, pcm_s16le)
        }

        fn stop_audio_session(
            &self,
            session_id: SessionId,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.inner.stop_audio_session(session_id)
        }

        fn cancel_audio_session(
            &self,
            session_id: SessionId,
        ) -> BoxFuture<'static, Result<(), BackendError>> {
            self.inner.cancel_audio_session(session_id)
        }
    }

    fn remote_with_occupied(
        occupied_port: u16,
    ) -> (RemoteInputService, Arc<RecordingRemoteInputRuntime>) {
        let inner = Arc::new(RecordingRemoteInputRuntime::default());
        let runtime: Arc<dyn RemoteInputRuntimeAdapter> = if occupied_port == 0 {
            inner.clone()
        } else {
            Arc::new(RejectingPortRuntime {
                inner: inner.clone(),
                occupied_port,
            })
        };
        let service = RemoteInputService::new(runtime, 8443, "en").unwrap();
        let publisher_owner = OpenLessBackend::blocked_startup(
            BackendConfig::for_profile(
                PlatformProfile::portable().with_capabilities(Default::default()),
            ),
            BackendError::new(BackendErrorCode::Platform, "fixture"),
        );
        service.bind_event_publisher(publisher_owner.event_publisher());
        (service, inner)
    }

    #[tokio::test]
    async fn reconcile_switches_running_port_and_rolls_back() {
        let (remote, runtime) = remote_with_occupied(0);
        remote
            .configure(RemoteInputConfig {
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
    async fn reconcile_propagates_occupied_port_bind_failure_for_rollback() {
        let (remote, runtime) = remote_with_occupied(9999);
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();

        let err = reconcile_remote_input(&remote, true, 9999)
            .await
            .expect_err("occupied port must fail restore reconciliation");
        assert!(err.message.contains("restore_remote_input_failed"));
        assert!(!remote.status().unwrap().running);

        // Journal rollback invokes reconcile with the previous working port.
        reconcile_remote_input(&remote, true, 8443).await.unwrap();
        assert!(remote.status().unwrap().running);
        assert_eq!(remote.status().unwrap().port, 8443);
        assert_eq!(runtime.server_start_count(), 2);
    }

    #[tokio::test]
    async fn reconcile_rejects_invalid_port_and_checks_unsupported_capability() {
        let (remote, runtime) = remote_with_occupied(0);
        remote
            .configure(RemoteInputConfig {
                enabled: true,
                port: 8443,
            })
            .await
            .unwrap();

        assert!(reconcile_remote_input(&remote, true, 0).await.is_err());
        assert_eq!(remote.status().unwrap().port, 8443);
        assert_eq!(runtime.server_stop_count(), 0);

        let unsupported = UnsupportedDomainServices;
        reconcile_remote_input(&unsupported, false, 8443)
            .await
            .unwrap();
        assert!(reconcile_remote_input(&unsupported, true, 8443)
            .await
            .is_err());
    }
}
