//! Passive microphone discovery and preview eligibility have different permission requirements.
use crate::DesktopPlatform;
use crate::{BackendError, MicrophoneDevice, OpenLessBackend, PermissionState};

impl DesktopPlatform {
    pub fn allows_device_list(self, permission: PermissionState) -> bool {
        matches!(
            permission,
            PermissionState::Granted | PermissionState::Unsupported
        ) || (self == Self::Linux && permission == PermissionState::Unknown)
    }

    pub fn preview_input(
        self,
        permission: Option<PermissionState>,
        devices: &[MicrophoneDevice],
        preferred: &str,
        capturing: bool,
    ) -> Option<MicrophoneInput> {
        (!capturing
            && !devices.is_empty()
            && permission_allows_preview(permission, self == Self::Linux))
        .then(|| MicrophoneInput::selected(preferred, devices))
    }
}

impl OpenLessBackend {
    /// Returns the host's endpoints in order. Addressing by name rather than by ID
    /// requires merging duplicates at the preference boundary.
    pub async fn scan_microphones(
        &self,
        platform: DesktopPlatform,
    ) -> Result<(PermissionState, Vec<MicrophoneDevice>), BackendError> {
        let api = &self.services().platform;
        let permission = api.permission_snapshot().await?.microphone;
        let devices = if platform.allows_device_list(permission) {
            api.microphone_devices().await?
        } else {
            Vec::new()
        };
        Ok((permission, devices))
    }
}

pub use crate::audio::smart_mic::smart_mic_included;

pub fn smart_mic_exclusions(excluded: &[String], name: &str, include: bool) -> Vec<String> {
    let mut result = excluded.to_vec();
    result.retain(|item| item.trim() != name.trim());
    if !include {
        result.push(name.to_owned());
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicEmptyState {
    Checking,
    Denied,
    MissingDevice,
    Unknown,
}

impl MicEmptyState {
    pub fn can_retry_scan(self, permission: Option<PermissionState>) -> bool {
        self == Self::MissingDevice || permission.is_none()
    }
}

/// A failed scan does not prove that the device is missing.
pub fn classify_mic_empty_state(
    permission: Option<PermissionState>,
    scanning: bool,
    scanned: bool,
    load_failed: bool,
) -> MicEmptyState {
    if scanning && (permission.is_none() || !scanned) {
        return MicEmptyState::Checking;
    }
    match permission {
        Some(PermissionState::Denied | PermissionState::Restricted) => MicEmptyState::Denied,
        Some(
            PermissionState::NoDevice | PermissionState::Granted | PermissionState::Unsupported,
        ) => MicEmptyState::MissingDevice,
        Some(PermissionState::Unknown) => MicEmptyState::Unknown,
        None if load_failed || scanned => MicEmptyState::Unknown,
        None => MicEmptyState::Checking,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicrophoneAvailability {
    Devices,
    Checking,
    Empty(MicEmptyState),
}

pub fn availability(
    platform: DesktopPlatform,
    permission: Option<PermissionState>,
    devices_empty: bool,
    loading: bool,
    load_failed: bool,
) -> MicrophoneAvailability {
    let permitted = permission.is_some_and(|state| platform.allows_device_list(state));
    if permitted && !devices_empty {
        return MicrophoneAvailability::Devices;
    }
    if loading && permission.is_none() {
        return MicrophoneAvailability::Checking;
    }
    MicrophoneAvailability::Empty(classify_mic_empty_state(
        permission,
        loading,
        permission.is_some() || load_failed,
        load_failed,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicrophoneInput {
    Default,
    Named(String),
}

impl MicrophoneInput {
    // Desktop preferences identify a device by name. The same endpoint may
    // be enumerated twice, but it must never own two selected rows or meters.
    pub fn choices(devices: Vec<MicrophoneDevice>) -> Vec<MicrophoneDevice> {
        let mut choices = Vec::<MicrophoneDevice>::new();
        for device in devices {
            if device.name.trim().is_empty() {
                continue;
            }
            if let Some(previous) = choices.iter_mut().find(|d| d.name == device.name) {
                previous.is_default |= device.is_default;
            } else {
                choices.push(device);
            }
        }
        choices
    }

    pub fn selected(preferred: &str, devices: &[MicrophoneDevice]) -> Self {
        if !preferred.trim().is_empty() && devices.iter().any(|d| d.name == preferred) {
            Self::Named(preferred.to_owned())
        } else {
            Self::Default
        }
    }

    pub fn name(&self) -> Option<String> {
        match self {
            Self::Default => None,
            Self::Named(name) => Some(name.clone()),
        }
    }
}

fn permission_allows_preview(permission: Option<PermissionState>, native_linux: bool) -> bool {
    permission == Some(PermissionState::Granted)
        || (native_linux && permission == Some(PermissionState::Unsupported))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passive_linux_device_queries_do_not_authorize_preview() {
        use DesktopPlatform::*;
        let devices = vec![MicrophoneDevice {
            id: "1".into(),
            name: "Desk".into(),
            is_default: true,
        }];
        assert!(Linux.allows_device_list(PermissionState::Unknown));
        assert!(!MacOs.allows_device_list(PermissionState::Unknown));
        assert!(Linux
            .preview_input(Some(PermissionState::Unknown), &devices, "", false)
            .is_none());
        assert!(Linux
            .preview_input(Some(PermissionState::Unsupported), &devices, "", false)
            .is_some());
        assert!(Linux
            .preview_input(Some(PermissionState::Granted), &devices, "", true)
            .is_none());
    }

    #[test]
    fn exclusions_use_trimmed_identity_and_replace_previous_values() {
        let excluded = vec!["USB".into(), " Desk ".into()];
        assert!(!smart_mic_included(&excluded, "Desk"));
        assert_eq!(smart_mic_exclusions(&excluded, "Desk", true), ["USB"]);
        assert_eq!(
            smart_mic_exclusions(&excluded, "Desk", false),
            ["USB", "Desk"]
        );
    }

    #[test]
    fn duplicate_endpoint_names_have_one_selectable_meter_and_keep_default_identity() {
        let device = |name: &str, is_default| MicrophoneDevice {
            id: name.into(),
            name: name.into(),
            is_default,
        };
        let options = MicrophoneInput::choices(vec![
            device("Desk", false),
            device("", false),
            device("Desk", true),
            device("USB", false),
        ]);
        assert_eq!(options, [device("Desk", true), device("USB", false)]);
    }

    #[test]
    fn preview_requires_authorization_even_when_passive_enumeration_is_available() {
        use PermissionState::*;
        for linux in [false, true] {
            for rejected in [
                None,
                Some(Unknown),
                Some(Denied),
                Some(Restricted),
                Some(NoDevice),
            ] {
                assert!(!permission_allows_preview(rejected, linux));
            }
            assert!(permission_allows_preview(Some(Granted), linux));
            assert_eq!(permission_allows_preview(Some(Unsupported), linux), linux);
        }
    }

    #[test]
    fn mic_row_mode_aligns_empty_granted_and_failed_scans_with_tray() {
        assert_eq!(
            availability(
                DesktopPlatform::MacOs,
                Some(PermissionState::Granted),
                false,
                false,
                false
            ),
            MicrophoneAvailability::Devices
        );
        assert_eq!(
            availability(
                DesktopPlatform::MacOs,
                Some(PermissionState::Granted),
                true,
                false,
                false
            ),
            MicrophoneAvailability::Empty(MicEmptyState::MissingDevice)
        );
        assert_eq!(
            availability(
                DesktopPlatform::MacOs,
                Some(PermissionState::Unsupported),
                true,
                false,
                false
            ),
            MicrophoneAvailability::Empty(MicEmptyState::MissingDevice)
        );
        assert_eq!(
            availability(DesktopPlatform::MacOs, None, true, true, false),
            MicrophoneAvailability::Checking
        );
        assert_eq!(
            availability(DesktopPlatform::MacOs, None, true, false, true),
            MicrophoneAvailability::Empty(MicEmptyState::Unknown)
        );
        assert_eq!(
            availability(
                DesktopPlatform::MacOs,
                Some(PermissionState::Unknown),
                true,
                false,
                false
            ),
            MicrophoneAvailability::Empty(MicEmptyState::Unknown)
        );
    }

    #[test]
    fn mic_empty_state_never_maps_unknown_or_error_to_missing_device() {
        assert_eq!(
            classify_mic_empty_state(None, true, false, false),
            MicEmptyState::Checking
        );
        assert_eq!(
            classify_mic_empty_state(None, false, false, false),
            MicEmptyState::Checking
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Unknown), false, true, false),
            MicEmptyState::Unknown
        );
        assert_eq!(
            classify_mic_empty_state(None, false, true, true),
            MicEmptyState::Unknown
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Denied), false, true, false),
            MicEmptyState::Denied
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Restricted), false, true, false),
            MicEmptyState::Denied
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::NoDevice), false, true, false),
            MicEmptyState::MissingDevice
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Granted), false, true, false),
            MicEmptyState::MissingDevice
        );
        assert_eq!(
            classify_mic_empty_state(Some(PermissionState::Unsupported), false, true, false),
            MicEmptyState::MissingDevice
        );
    }
}
