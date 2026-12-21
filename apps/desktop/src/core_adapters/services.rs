use super::*;

pub(super) struct NativeRemoteInputRuntimeAdapter {
    app: AppHandleSlot,
    server: Arc<tokio::sync::Mutex<Option<crate::remote_server::RemoteServerHandle>>>,
}

impl NativeRemoteInputRuntimeAdapter {
    pub(super) fn new(app: AppHandleSlot) -> Self {
        Self {
            app,
            server: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    fn app_handle(&self) -> Result<AppHandle, BackendError> {
        self.app.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Desktop host is not available",
            )
        })
    }

    fn backend(&self) -> Result<Arc<openless_core::OpenLessBackend>, BackendError> {
        let app = self.app_handle()?;
        desktop_host::backend(&app).ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "core backend state is unavailable",
            )
        })
    }
}

impl openless_core::RemoteInputRuntimeAdapter for NativeRemoteInputRuntimeAdapter {
    fn load_pairing_pin(
        &self,
    ) -> BoxFuture<'static, Result<Option<openless_core::SecretValue>, BackendError>> {
        let app = self.app_handle();
        Box::pin(async move {
            let app = app?;
            crate::remote_server::load_or_create_pin(&app)
                .map(openless_core::SecretValue::new)
                .map(Some)
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Persistence,
                        format!("persist pairing PIN failed: {error}"),
                    )
                })
        })
    }

    fn persist_pairing_pin(
        &self,
        pin: openless_core::SecretValue,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let app = self.app_handle();
        Box::pin(async move {
            crate::remote_server::save_pin(&app?, pin.expose_secret()).map_err(|error| {
                BackendError::new(
                    BackendErrorCode::Persistence,
                    format!("persist pairing PIN failed: {error}"),
                )
            })
        })
    }

    fn start_server(
        &self,
        config: openless_core::RemoteInputServerConfig,
    ) -> BoxFuture<'static, Result<openless_core::RemoteInputServerBinding, BackendError>> {
        let app = self.app_handle();
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            let app = app?;
            let backend = desktop_host::backend(&app).ok_or_else(|| {
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "core backend state is unavailable",
                )
            })?;
            let handle = crate::remote_server::start(crate::remote_server::RemoteServerConfig {
                port: config.port,
                backend,
                app,
            })
            .await
            .map_err(|message| BackendError::new(BackendErrorCode::Platform, message))?;
            let binding = openless_core::RemoteInputServerBinding {
                port: handle.bound_port,
                urls: crate::remote_server::access_urls(handle.bound_port),
                urls_stale: false,
                ca_fingerprint_sha256: Some(handle.ca_fingerprint_sha256.clone()),
            };
            *server.lock().await = Some(handle);
            Ok(binding)
        })
    }

    fn stop_server(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let server = Arc::clone(&self.server);
        Box::pin(async move {
            if let Some(handle) = server.lock().await.take() {
                handle.shutdown().await;
            }
            Ok(())
        })
    }

    fn list_local_ips(&self) -> BoxFuture<'static, Result<Vec<String>, BackendError>> {
        Box::pin(async {
            Ok(crate::remote_server::local_lan_ipv4s()
                .iter()
                .map(ToString::to_string)
                .collect())
        })
    }

    fn start_audio_session(
        &self,
        insert_text: bool,
    ) -> BoxFuture<'static, Result<openless_core::SessionId, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            let backend = backend?;
            if !backend.snapshot().running {
                backend.start().await?;
            }
            backend
                .start_external_dictation_with_options(openless_core::DictationStartOptions {
                    insert_text,
                    ..openless_core::DictationStartOptions::default()
                })
                .await
        })
    }

    fn feed_audio(
        &self,
        session_id: openless_core::SessionId,
        pcm_s16le: Vec<u8>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.feed_external_pcm(session_id, &pcm_s16le) })
    }

    fn stop_audio_session(
        &self,
        session_id: openless_core::SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            backend?
                .stop_dictation_session(session_id)
                .await
                .map(|_| ())
        })
    }

    fn cancel_audio_session(
        &self,
        session_id: openless_core::SessionId,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        let backend = self.backend();
        Box::pin(async move { backend?.cancel_dictation(Some(session_id)).await })
    }

    fn read_audio_history(
        &self,
        session_id: SessionId,
    ) -> BoxFuture<'static, Result<Option<openless_core::DictationSession>, BackendError>> {
        let backend = self.backend();
        Box::pin(async move {
            Ok(backend?
                .list_history()?
                .into_iter()
                .find(|entry| entry.id == session_id.to_string()))
        })
    }
}

pub(super) struct NativePlatformApi {
    app: AppHandleSlot,
    hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
    backend: BackendSlot,
}

impl NativePlatformApi {
    pub(super) fn new(
        app: AppHandleSlot,
        hotkey_status: Arc<Mutex<openless_core::HotkeyStatus>>,
        backend: BackendSlot,
    ) -> Self {
        Self {
            app,
            hotkey_status,
            backend,
        }
    }

    fn app_handle(&self) -> Result<AppHandle, BackendError> {
        self.app.lock().clone().ok_or_else(|| {
            BackendError::new(
                BackendErrorCode::InvalidState,
                "Desktop host is not available",
            )
        })
    }
}

async fn permission_snapshot() -> Result<openless_core::PermissionSnapshot, BackendError> {
    runtime::spawn_blocking(|| openless_core::PermissionSnapshot {
        microphone: crate::permissions::check_microphone(),
        accessibility: crate::permissions::check_accessibility(),
    })
    .await
    .map_err(platform_error)
}

fn publish_permissions(backend: &BackendSlot, snapshot: openless_core::PermissionSnapshot) {
    let core = backend.lock().as_ref().and_then(std::sync::Weak::upgrade);
    if let Some(core) = core {
        core.event_publisher().publish(
            None,
            openless_core::BackendEventKind::PermissionChanged(snapshot),
        );
    }
}

impl openless_core::PlatformApi for NativePlatformApi {
    fn capabilities(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PlatformCapabilities, BackendError>> {
        let capabilities = self
            .backend
            .lock()
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .map(|backend| backend.platform_capabilities().clone())
            .unwrap_or_else(crate::build_identity::platform_capabilities);
        Box::pin(async move { Ok(capabilities) })
    }

    fn microphone_devices(
        &self,
    ) -> BoxFuture<'static, Result<Vec<openless_core::MicrophoneDevice>, BackendError>> {
        Box::pin(async move {
            {
                let devices = runtime::spawn_blocking(crate::recorder::list_input_devices)
                    .await
                    .map_err(platform_error)?
                    .map_err(capture::map_recorder_error)?;
                Ok(devices
                    .into_iter()
                    .map(|device| openless_core::MicrophoneDevice {
                        id: device.name.clone(),
                        name: device.name,
                        is_default: device.is_default,
                    })
                    .collect())
            }
        })
    }

    fn microphone_permission(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        Box::pin(async { permission_snapshot().await })
    }

    fn accessibility_permission(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        self.microphone_permission()
    }

    fn request_microphone_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let app = self.app_handle();
        let backend = self.backend.clone();
        Box::pin(async move {
            let app = app?;
            #[cfg(target_os = "macos")]
            {
                let _ = app.messages.try_send(openless_ui::HostMessage::Action(
                    openless_core::HostAction::FocusMain,
                ));
                let microphone = crate::permissions::request_microphone().await;
                let accessibility =
                    runtime::spawn_blocking(crate::permissions::check_accessibility)
                        .await
                        .map_err(platform_error)?;
                publish_permissions(
                    &backend,
                    openless_core::PermissionSnapshot {
                        microphone,
                        accessibility,
                    },
                );
            }
            #[cfg(windows)]
            {
                let snapshot = permission_snapshot().await?;
                if snapshot.microphone != openless_core::PermissionState::Granted {
                    app.messages
                        .try_send(openless_ui::HostMessage::Action(
                            openless_core::HostAction::OpenSystemSettings("microphone".into()),
                        ))
                        .map_err(platform_error)?;
                }
                publish_permissions(&backend, snapshot);
            }
            Ok(())
        })
    }

    fn request_accessibility_permission(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        #[cfg(windows)]
        return Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Windows has no global accessibility permission",
            ))
        });
        #[cfg(target_os = "macos")]
        {
            let backend = self.backend.clone();
            Box::pin(async move {
                let snapshot = runtime::spawn_blocking(|| openless_core::PermissionSnapshot {
                    accessibility: crate::permissions::request_accessibility(),
                    microphone: crate::permissions::check_microphone(),
                })
                .await
                .map_err(platform_error)?;
                publish_permissions(&backend, snapshot);
                Ok(())
            })
        }
    }

    fn hotkey_status(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::HotkeyStatus, BackendError>> {
        {
            let hotkey_status = Arc::clone(&self.hotkey_status);
            Box::pin(async move { Ok(hotkey_status.lock().clone()) })
        }
    }
}
