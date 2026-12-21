pub(crate) use openless_core::PermissionState as PermissionStatus;

mod platform {
    use super::PermissionStatus;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{SampleFormat, StreamConfig};
    use std::time::Duration;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    pub fn check_accessibility() -> PermissionStatus {
        PermissionStatus::Unsupported
    }

    pub fn request_accessibility() -> PermissionStatus {
        PermissionStatus::Unsupported
    }

    pub fn check_microphone() -> PermissionStatus {
        {
            if windows_microphone_registry_denied() {
                log::warn!("[mic] Windows microphone privacy registry is denied");
                return PermissionStatus::Denied;
            }

            let host = cpal::default_host();
            let Some(device) = host.default_input_device() else {
                log::warn!("[mic] no default input device");
                return PermissionStatus::NoDevice;
            };
            let supported = match device.default_input_config() {
                Ok(config) => config,
                Err(err) => return classify_audio_probe_error(err.to_string()),
            };
            let sample_format = supported.sample_format();
            let config: StreamConfig = supported.config();
            match probe_input_stream(&device, config, sample_format) {
                Ok(()) => PermissionStatus::Granted,
                Err(message) => classify_audio_probe_error(message),
            }
        }
    }

    pub fn request_microphone() -> PermissionStatus {
        check_microphone()
    }

    fn classify_audio_probe_error(message: String) -> PermissionStatus {
        let lower = message.to_lowercase();
        log::warn!("[mic] input probe failed: {message}");
        if crate::recorder::is_no_device_error(&lower) {
            PermissionStatus::NoDevice
        } else if lower.contains("denied")
            || lower.contains("permission")
            || lower.contains("authoriz")
            || lower.contains("access")
        {
            PermissionStatus::Denied
        } else {
            PermissionStatus::Unknown
        }
    }

    fn probe_input_stream(
        device: &cpal::Device,
        config: StreamConfig,
        sample_format: SampleFormat,
    ) -> Result<(), String> {
        let err_cb = |err| log::warn!("[mic] probe stream error: {err}");

        macro_rules! build_probe {
            ($t:ty) => {
                device
                    .build_input_stream::<$t, _, _>(
                        config,
                        move |_data: &[$t], _info| {},
                        err_cb,
                        None,
                    )
                    .map_err(|e| e.to_string())
            };
        }

        let stream = match sample_format {
            SampleFormat::F32 => build_probe!(f32),
            SampleFormat::F64 => build_probe!(f64),
            SampleFormat::I24 => build_probe!(cpal::I24),
            SampleFormat::U24 => build_probe!(cpal::U24),
            SampleFormat::I16 => build_probe!(i16),
            SampleFormat::U16 => build_probe!(u16),
            SampleFormat::I32 => build_probe!(i32),
            SampleFormat::U32 => build_probe!(u32),
            SampleFormat::I64 => build_probe!(i64),
            SampleFormat::U64 => build_probe!(u64),
            SampleFormat::I8 => build_probe!(i8),
            SampleFormat::U8 => build_probe!(u8),
            other => Err(format!("unsupported sample format: {other:?}")),
        }?;

        stream.play().map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(120));
        drop(stream);
        Ok(())
    }

    fn windows_microphone_registry_denied() -> bool {
        candidate_microphone_registry_paths()
            .into_iter()
            .any(|path| registry_value_is_deny(&path))
    }

    fn candidate_microphone_registry_paths() -> Vec<String> {
        let mut paths = vec![
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone".to_string(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged".to_string(),
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone".to_string(),
        ];

        if let Ok(exe) = std::env::current_exe() {
            if let Some(encoded) = exe.to_str().map(|path| path.replace('\\', "#")) {
                paths.push(format!(
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged\{encoded}"
                ));
            }
        }

        paths
    }

    fn registry_value_is_deny(path: &str) -> bool {
        {
            let Some((root, subkey)) = path.split_once('\\') else {
                return false;
            };

            let hive = match root {
                "HKCU" => RegKey::predef(HKEY_CURRENT_USER),
                "HKLM" => RegKey::predef(HKEY_LOCAL_MACHINE),
                _ => return false,
            };

            match hive.open_subkey(subkey) {
                Ok(key) => match key.get_value::<String, _>("Value") {
                    Ok(value) => value.eq_ignore_ascii_case("Deny"),
                    Err(_) => false,
                },
                Err(_) => false,
            }
        }
    }
}

pub use platform::{
    check_accessibility, check_microphone, request_accessibility, request_microphone,
};

#[cfg(test)]
mod tests {
    use crate::recorder::is_no_device_error;

    #[test]
    fn no_device_errors_are_recognized() {
        for message in [
            "no default input device",
            "No input device is available",
            "device not found",
            "default device is not connected",
            "unplugged microphone",
        ] {
            assert!(
                is_no_device_error(&message.to_lowercase()),
                "should classify as no-device: {message}"
            );
        }
    }

    #[test]
    fn permission_errors_are_not_no_device() {
        for message in ["access denied", "permission denied", "not authorized"] {
            assert!(
                !is_no_device_error(&message.to_lowercase()),
                "should NOT classify as no-device: {message}"
            );
        }
    }
}
