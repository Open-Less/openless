//! System permission checks and requests for macOS and Windows.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    Restricted,
    NotApplicable,
    NoDevice,
}

pub(crate) fn is_no_device_error(lower: &str) -> bool {
    [
        "no default input device",
        "no default input",
        "no input device",
        "no device",
        "device not found",
        "device not available",
        "not connected",
        "unplugged",
        "disconnected",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern))
}

const RECORD_PERMISSION_GRANTED: i64 = 0x6772_6e74;
const RECORD_PERMISSION_DENIED: i64 = 0x6465_6e79;
const RECORD_PERMISSION_UNDETERMINED: i64 = 0x756e_6474;

pub(crate) fn map_record_permission(raw: i64) -> PermissionStatus {
    match raw {
        RECORD_PERMISSION_GRANTED => PermissionStatus::Granted,
        RECORD_PERMISSION_DENIED => PermissionStatus::Denied,
        RECORD_PERMISSION_UNDETERMINED => PermissionStatus::NotDetermined,
        _ => PermissionStatus::NotDetermined,
    }
}

pub(crate) fn map_capture_authorization(raw: i64) -> PermissionStatus {
    match raw {
        3 => PermissionStatus::Granted,
        2 => PermissionStatus::Denied,
        1 => PermissionStatus::Restricted,
        0 => PermissionStatus::NotDetermined,
        _ => PermissionStatus::NotDetermined,
    }
}

pub(crate) fn prefer_known_microphone_grant(
    previous_grant: bool,
    status: PermissionStatus,
) -> (bool, PermissionStatus) {
    match status {
        PermissionStatus::Granted => (true, PermissionStatus::Granted),
        PermissionStatus::Denied | PermissionStatus::Restricted => (false, status),
        PermissionStatus::NotDetermined if previous_grant => (true, PermissionStatus::Granted),
        other => (previous_grant, other),
    }
}

pub(crate) fn resolve_microphone_permission(
    audio_app: Option<PermissionStatus>,
    capture: PermissionStatus,
) -> PermissionStatus {
    if audio_app == Some(PermissionStatus::Granted) || capture == PermissionStatus::Granted {
        return PermissionStatus::Granted;
    }
    match (audio_app, capture) {
        (Some(PermissionStatus::Denied), _) | (_, PermissionStatus::Denied) => {
            PermissionStatus::Denied
        }
        (Some(PermissionStatus::Restricted), _) | (_, PermissionStatus::Restricted) => {
            PermissionStatus::Restricted
        }
        (Some(status), _) => status,
        (None, status) => status,
    }
}

pub(crate) fn microphone_status_after_request(
    before: PermissionStatus,
    requested: PermissionStatus,
    reread: PermissionStatus,
) -> PermissionStatus {
    if before == PermissionStatus::Granted
        || requested == PermissionStatus::Granted
        || reread == PermissionStatus::Granted
    {
        PermissionStatus::Granted
    } else {
        requested
    }
}

pub(crate) fn should_reset_microphone_tcc(status: PermissionStatus) -> bool {
    status != PermissionStatus::Granted
}

mod platform {
    use super::PermissionStatus;

    pub fn check_accessibility() -> PermissionStatus {
        PermissionStatus::NotApplicable
    }

    pub fn request_accessibility() -> PermissionStatus {
        PermissionStatus::NotApplicable
    }

    pub fn check_microphone() -> PermissionStatus {
        match crate::android::jni::android::with_android_env(|env, context| {
            crate::android::jni::android::check_self_permission(
                env,
                context,
                "android.permission.RECORD_AUDIO",
            )
        }) {
            Ok(true) => PermissionStatus::Granted,
            Ok(false) => PermissionStatus::Denied,
            Err(error) => {
                log::warn!("[mic] Android RECORD_AUDIO permission check failed: {error}");
                PermissionStatus::NotDetermined
            }
        }
    }

    pub fn request_microphone() -> PermissionStatus {
        match crate::android::jni::android::with_android_env(|env, context| {
            crate::android::jni::android::request_record_audio_permission(env, context)
        }) {
            Ok(true) => PermissionStatus::Granted,
            Ok(false) => PermissionStatus::NotDetermined,
            Err(error) => {
                log::warn!("[mic] Android RECORD_AUDIO permission request failed: {error}");
                check_microphone()
            }
        }
    }
}

pub use platform::{
    check_accessibility, check_microphone, request_accessibility, request_microphone,
};

pub fn has_microphone_input_device() -> bool {
    false
}

pub fn windows_microphone_access_explicitly_denied() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{
        is_no_device_error, map_capture_authorization, map_record_permission,
        microphone_status_after_request, prefer_known_microphone_grant,
        resolve_microphone_permission, should_reset_microphone_tcc, PermissionStatus,
        RECORD_PERMISSION_DENIED, RECORD_PERMISSION_GRANTED, RECORD_PERMISSION_UNDETERMINED,
    };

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

    #[test]
    fn record_permission_fourcc_values_keep_granted_distinct() {
        assert_eq!(
            map_record_permission(RECORD_PERMISSION_GRANTED),
            PermissionStatus::Granted
        );
        assert_eq!(
            map_record_permission(RECORD_PERMISSION_DENIED),
            PermissionStatus::Denied
        );
        assert_eq!(
            map_record_permission(RECORD_PERMISSION_UNDETERMINED),
            PermissionStatus::NotDetermined
        );
        assert_eq!(map_record_permission(3), PermissionStatus::NotDetermined);
    }

    #[test]
    fn capture_authorization_maps_authorized_to_granted() {
        assert_eq!(map_capture_authorization(3), PermissionStatus::Granted);
        assert_eq!(map_capture_authorization(2), PermissionStatus::Denied);
        assert_eq!(map_capture_authorization(1), PermissionStatus::Restricted);
        assert_eq!(
            map_capture_authorization(0),
            PermissionStatus::NotDetermined
        );
    }

    #[test]
    fn an_undetermined_reread_keeps_a_grant_from_earlier_in_the_process() {
        assert_eq!(
            prefer_known_microphone_grant(true, PermissionStatus::NotDetermined),
            (true, PermissionStatus::Granted)
        );
        assert_eq!(
            prefer_known_microphone_grant(false, PermissionStatus::NotDetermined),
            (false, PermissionStatus::NotDetermined)
        );
        assert_eq!(
            prefer_known_microphone_grant(true, PermissionStatus::Denied),
            (false, PermissionStatus::Denied)
        );
    }

    #[test]
    fn granted_capture_status_is_not_hidden_by_record_permission() {
        assert_eq!(
            resolve_microphone_permission(
                Some(PermissionStatus::NotDetermined),
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(
                Some(PermissionStatus::Denied),
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(None, PermissionStatus::Granted),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(
                Some(PermissionStatus::NotDetermined),
                PermissionStatus::Denied
            ),
            PermissionStatus::Denied
        );
    }

    #[test]
    fn re_request_and_reset_keep_an_already_granted_microphone() {
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::Granted,
                PermissionStatus::Denied,
                PermissionStatus::NotDetermined
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::NotDetermined,
                PermissionStatus::Denied,
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::NotDetermined,
                PermissionStatus::Denied,
                PermissionStatus::Denied
            ),
            PermissionStatus::Denied
        );
        assert!(!should_reset_microphone_tcc(PermissionStatus::Granted));
        assert!(should_reset_microphone_tcc(PermissionStatus::NotDetermined));
        assert!(should_reset_microphone_tcc(PermissionStatus::Denied));
    }
}
