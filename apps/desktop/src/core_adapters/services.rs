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
    fn load_paired_browsers(
        &self,
    ) -> BoxFuture<'static, Result<Vec<openless_core::domains::PairedBrowser>, BackendError>> {
        Box::pin(async move {
            let directory = crate::persistence::config_dir()
                .map_err(|e| BackendError::new(BackendErrorCode::Persistence, e.to_string()))?;
            openless_desktop_host::remote_server::browser::load_pairings(directory).await
        })
    }

    fn save_paired_browsers(
        &self,
        devices: Vec<openless_core::domains::PairedBrowser>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            let directory = crate::persistence::config_dir()
                .map_err(|e| BackendError::new(BackendErrorCode::Persistence, e.to_string()))?;
            openless_desktop_host::remote_server::browser::save_pairings(directory, devices).await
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
            })
            .await
            .map_err(|message| BackendError::new(BackendErrorCode::Platform, message))?;
            let binding = handle.binding.clone();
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
        Box::pin(async { Ok(crate::remote_server::local_lan_ipv4s()) })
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
        Box::pin(async move { backend?.read_history_entry(&session_id.to_string()) })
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

async fn microphone_snapshot(
    current: openless_core::PermissionState,
) -> Result<openless_core::PermissionSnapshot, BackendError> {
    #[cfg(target_os = "macos")]
    let current = crate::permissions::request_microphone(current).await;
    // Accessibility may change while the microphone sheet is open.
    let accessibility = runtime::spawn_blocking(crate::permissions::check_accessibility)
        .await
        .map_err(platform_error)?;
    Ok(openless_core::PermissionSnapshot {
        microphone: current,
        accessibility,
    })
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

    fn microphone_preview(
        &self,
        device: Option<String>,
    ) -> Option<openless_core::MicrophoneLevelReader> {
        let hub = warm_capture_hub();
        let mut preview = openless_desktop_audio::preview::InputPreview::start(move |session| {
            if crate::permissions::check_microphone() != openless_core::PermissionState::Granted {
                return Err(RecorderError::PermissionDenied);
            }
            hub.preview_input(device.as_deref(), session)
        })
        .ok()?;
        Some(Box::new(move || {
            preview.read().map_err(capture::map_recorder_error)
        }))
    }

    fn permission_snapshot(
        &self,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        Box::pin(async { permission_snapshot().await })
    }

    fn microphone_access_for_recording(
        &self,
    ) -> BoxFuture<'static, Result<Option<openless_core::PermissionState>, BackendError>> {
        let backend = self.backend.clone();
        Box::pin(async move {
            use openless_core::PermissionState;
            #[cfg(target_os = "macos")]
            let current = runtime::spawn_blocking(crate::permissions::check_microphone)
                .await
                .map_err(platform_error)?;
            #[cfg(windows)]
            let current = runtime::spawn_blocking(crate::permissions::recording_access)
                .await
                .map_err(platform_error)?;
            #[cfg(windows)]
            if crate::build_identity::is_verification() {
                log::info!("[microphone] recording access: {current:?}");
            }
            if current == PermissionState::Granted {
                return Ok(Some(current));
            }
            // Undeclared WinRT capability leaves the decision to native device open.
            #[cfg(windows)]
            if current == PermissionState::Unknown {
                return Ok(None);
            }
            let snapshot = microphone_snapshot(current).await?;
            let microphone = snapshot.microphone;
            publish_permissions(&backend, snapshot);
            Ok(Some(microphone))
        })
    }

    fn request_permission(
        &self,
        target: openless_core::permissions::PermissionTarget,
    ) -> BoxFuture<'static, Result<openless_core::PermissionSnapshot, BackendError>> {
        use openless_core::permissions::PermissionTarget;
        let app = self.app_handle();
        Box::pin(async move {
            #[cfg(target_os = "macos")]
            match target {
                PermissionTarget::Microphone => {
                    app?.queue_action(openless_core::HostAction::FocusMain)?;
                    let current = runtime::spawn_blocking(crate::permissions::check_microphone)
                        .await
                        .map_err(platform_error)?;
                    microphone_snapshot(current).await
                }
                PermissionTarget::Accessibility => {
                    runtime::spawn_blocking(|| openless_core::PermissionSnapshot {
                        accessibility: crate::permissions::request_accessibility(),
                        microphone: crate::permissions::check_microphone(),
                    })
                    .await
                    .map_err(platform_error)
                }
            }
            #[cfg(windows)]
            {
                if target == PermissionTarget::Accessibility {
                    return Err(BackendError::new(
                        BackendErrorCode::Unsupported,
                        "Windows has no global accessibility permission",
                    ));
                }
                let snapshot = permission_snapshot().await?;
                if snapshot.microphone != openless_core::PermissionState::Granted {
                    app?.try_action(openless_core::HostAction::OpenSystemSettings(
                        "microphone".into(),
                    ))?;
                }
                Ok(snapshot)
            }
        })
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
