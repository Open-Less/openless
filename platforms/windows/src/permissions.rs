//! A settings query must never create an audio client or start a capture.
//! Endpoint availability and the privacy decision are independent signals.

pub use openless_core::PermissionState as PermissionStatus;
use PermissionStatus::*;

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Endpoint {
    Available,
    Missing,
    Inaccessible,
    Unknown,
}

#[cfg(any(windows, test))]
fn microphone_status(
    privacy: PermissionStatus,
    endpoint: impl FnOnce() -> Endpoint,
) -> PermissionStatus {
    if matches!(privacy, Denied | Restricted) {
        return privacy;
    }
    match endpoint() {
        Endpoint::Missing => NoDevice,
        Endpoint::Inaccessible => Denied,
        Endpoint::Available => privacy,
        Endpoint::Unknown => Unknown,
    }
}

#[cfg(any(windows, test))]
fn privacy_status(
    application: PermissionStatus,
    device_class: impl FnOnce() -> PermissionStatus,
    deny_toggle: impl FnOnce() -> bool,
) -> PermissionStatus {
    // Per-app policies may override the device-wide switch. A registry Allow
    // alone never proves that the OS will let this process record.
    match application {
        Granted | Denied | Restricted => application,
        _ => match device_class() {
            known @ (Granted | Denied | Restricted) => known,
            _ if deny_toggle() => Denied,
            _ => Unknown,
        },
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{
        core::{HRESULT, HSTRING},
        Devices::Enumeration::{DeviceAccessInformation, DeviceAccessStatus, DeviceClass},
        Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
        Win32::{
            Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED, RPC_E_CHANGED_MODE},
            Media::Audio::{eCapture, eConsole, IMMDeviceEnumerator, MMDeviceEnumerator},
            System::{
                Com::{CoCreateInstance, CLSCTX_ALL},
                WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
            },
        },
    };
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        RegKey,
    };

    const PRIVACY: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

    fn consent(key: &RegKey, path: &str) -> Option<String> {
        key.open_subkey(path).ok()?.get_value("Value").ok()
    }

    // Unpackaged desktop programs may lack a declared WinRT capability.
    // A general "Allow" alone says nothing about desktop application access.
    fn denied_by_toggle() -> bool {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
        let desktop = format!(r"{PRIVACY}\NonPackaged");
        let group = consent(&user, &desktop);
        let per_app = std::env::current_exe().ok().and_then(|exe| {
            let path = exe.to_str()?.replace('\\', "#");
            consent(&user, &format!(r"{desktop}\{path}"))
        });
        [
            consent(&machine, PRIVACY),
            consent(&user, PRIVACY),
            per_app,
            group,
        ]
        .iter()
        .flatten()
        .any(|value| value.eq_ignore_ascii_case("deny"))
    }

    fn device_class() -> PermissionStatus {
        match DeviceAccessInformation::CreateFromDeviceClass(DeviceClass::AudioCapture)
            .and_then(|info| info.CurrentStatus())
        {
            Ok(DeviceAccessStatus::Allowed) => Granted,
            Ok(DeviceAccessStatus::DeniedBySystem) => Restricted,
            Ok(DeviceAccessStatus::DeniedByUser) => Denied,
            _ => Unknown,
        }
    }

    fn capability() -> PermissionStatus {
        match AppCapability::Create(&HSTRING::from("microphone")).and_then(|c| c.CheckAccess()) {
            Ok(AppCapabilityAccessStatus::Allowed) => Granted,
            Ok(AppCapabilityAccessStatus::DeniedByUser) => Denied,
            Ok(AppCapabilityAccessStatus::DeniedBySystem) => Restricted,
            _ => Unknown,
        }
    }

    fn endpoint() -> Endpoint {
        // SAFETY: the current thread has an apartment for the entire query.
        // Both COM objects are released before the runtime is uninitialized.
        let enumerator: IMMDeviceEnumerator =
            match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                Ok(enumerator) => enumerator,
                Err(_) => return Endpoint::Unknown,
            };
        // Match CPAL's capture role. No Activate, Initialize, or Start calls.
        match unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) } {
            Ok(_) => Endpoint::Available,
            Err(error) if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => {
                Endpoint::Missing
            }
            Err(error) if error.code() == E_ACCESSDENIED => Endpoint::Inaccessible,
            Err(_) => Endpoint::Unknown,
        }
    }

    // The recorder will open the chosen endpoint itself. Do not enumerate
    // the default device a second time, or reject a valid non-default input.
    pub fn recording_access() -> PermissionStatus {
        query_access(false)
    }

    pub fn check_microphone() -> PermissionStatus {
        query_access(true)
    }

    fn query_access(check_endpoint: bool) -> PermissionStatus {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // SAFETY: only our successful RoInitialize is balanced here.
                unsafe { RoUninitialize() };
            }
        }
        let _apartment = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => Some(Apartment),
            Err(error) if error.code() == RPC_E_CHANGED_MODE => None,
            Err(_) => return privacy_status(Unknown, || Unknown, denied_by_toggle),
        };
        let access = privacy_status(capability(), device_class, denied_by_toggle);
        if check_endpoint {
            microphone_status(access, endpoint)
        } else {
            access
        }
    }
}

#[cfg(windows)]
pub use platform::{check_microphone, recording_access};

pub fn check_accessibility() -> PermissionStatus {
    // Windows has no system-wide AX permission. UIPI is target-specific.
    Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_privacy_denial_short_circuits_device_discovery() {
        for status in [Denied, Restricted] {
            assert_eq!(
                microphone_status(status, || panic!("must not probe")),
                status
            );
        }
        assert_eq!(privacy_status(Denied, || Granted, || false), Denied);
        assert_eq!(privacy_status(Restricted, || Granted, || false), Restricted);
        assert_eq!(privacy_status(Unknown, || Denied, || false), Denied);
        assert_eq!(privacy_status(Unknown, || Unknown, || true), Denied);
        assert_eq!(
            privacy_status(
                Granted,
                || panic!("device override"),
                || panic!("registry override")
            ),
            Granted
        );
    }

    #[test]
    fn an_endpoint_is_never_proof_of_access() {
        assert_eq!(microphone_status(Unknown, || Endpoint::Available), Unknown);
        assert_eq!(microphone_status(Granted, || Endpoint::Missing), NoDevice);
        assert_eq!(
            microphone_status(Granted, || Endpoint::Inaccessible),
            Denied
        );
        assert_eq!(microphone_status(Granted, || Endpoint::Unknown), Unknown);
        assert_eq!(privacy_status(Unknown, || Unknown, || false), Unknown);
        assert_eq!(privacy_status(Unknown, || Granted, || false), Granted);
    }

    #[cfg(windows)]
    #[test]
    fn querying_inside_the_callers_apartment_preserves_its_ownership() {
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        std::thread::spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let _ = check_microphone();
            assert_eq!(CoInitializeEx(None, COINIT_APARTMENTTHREADED).0, 1);
            CoUninitialize();
            CoUninitialize();
        })
        .join()
        .unwrap();
    }
}
