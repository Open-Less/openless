use super::{build_identity, map_recorder_error, permissions, recorder};
use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, HotkeyStatus, MicrophoneDevice, PermissionSnapshot,
    PermissionState, PlatformCapabilities,
};

pub(super) struct Platform;
type Reply<T> = BoxFuture<'static, Result<T, BackendError>>;

fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, BackendError> + Send + 'static,
) -> Reply<T> {
    Box::pin(async move {
        super::executor()
            .spawn_blocking(work)
            .await
            .map_err(|e| BackendError::new(BackendErrorCode::Platform, e.to_string()))?
    })
}

#[cfg(windows)]
fn foreground() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    }
    pid == std::process::id()
}

#[cfg(target_os = "macos")]
fn foreground() -> bool {
    crate::selection::current_front_app_pid() == Some(std::process::id() as i32)
}

impl openless_core::PlatformApi for Platform {
    fn capabilities(&self) -> Reply<PlatformCapabilities> {
        Box::pin(async { Ok(build_identity::platform_capabilities()) })
    }

    fn microphone_devices(&self) -> Reply<Vec<MicrophoneDevice>> {
        blocking(|| {
            Ok(recorder::list_input_devices()
                .map_err(map_recorder_error)?
                .into_iter()
                .map(|device| MicrophoneDevice {
                    id: device.name.clone(),
                    name: device.name,
                    is_default: device.is_default,
                })
                .collect())
        })
    }

    fn microphone_permission(&self) -> Reply<PermissionSnapshot> {
        blocking(|| {
            Ok(PermissionSnapshot {
                microphone: permissions::check_microphone(),
                accessibility: permissions::check_accessibility(),
            })
        })
    }

    fn accessibility_permission(&self) -> Reply<PermissionSnapshot> {
        blocking(|| {
            Ok(PermissionSnapshot {
                microphone: PermissionState::Unknown,
                accessibility: permissions::check_accessibility(),
            })
        })
    }

    fn request_microphone_permission(&self) -> Reply<()> {
        blocking(|| {
            if !foreground() {
                return Err(BackendError::new(
                    BackendErrorCode::InvalidState,
                    "Bring OpenLess to the foreground to request microphone access",
                ));
            }
            permissions::request_microphone();
            Ok(())
        })
    }

    fn request_accessibility_permission(&self) -> Reply<()> {
        blocking(|| {
            permissions::request_accessibility();
            Ok(())
        })
    }

    fn hotkey_status(&self) -> Reply<HotkeyStatus> {
        Box::pin(async {
            Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "Shortcut status is managed by the desktop application",
            ))
        })
    }
}
