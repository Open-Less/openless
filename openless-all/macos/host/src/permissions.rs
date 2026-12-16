pub(crate) use openless_core::PermissionState as PermissionStatus;

const RECORD_PERMISSION_GRANTED: i64 = 0x6772_6e74;
const RECORD_PERMISSION_DENIED: i64 = 0x6465_6e79;
const RECORD_PERMISSION_UNDETERMINED: i64 = 0x756e_6474;

pub(crate) fn map_record_permission(raw: i64) -> PermissionStatus {
    match raw {
        RECORD_PERMISSION_GRANTED => PermissionStatus::Granted,
        RECORD_PERMISSION_DENIED => PermissionStatus::Denied,
        RECORD_PERMISSION_UNDETERMINED => PermissionStatus::Unknown,
        _ => PermissionStatus::Unknown,
    }
}

pub(crate) fn map_capture_authorization(raw: i64) -> PermissionStatus {
    match raw {
        3 => PermissionStatus::Granted,
        2 => PermissionStatus::Denied,
        1 => PermissionStatus::Restricted,
        0 => PermissionStatus::Unknown,
        _ => PermissionStatus::Unknown,
    }
}

pub(crate) fn prefer_known_microphone_grant(
    previous_grant: bool,
    status: PermissionStatus,
) -> (bool, PermissionStatus) {
    match status {
        PermissionStatus::Granted => (true, PermissionStatus::Granted),
        PermissionStatus::Denied | PermissionStatus::Restricted => (false, status),
        PermissionStatus::Unknown if previous_grant => (true, PermissionStatus::Granted),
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

mod platform {
    use super::PermissionStatus;
    use crate::ax::AXIsProcessTrusted;
    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::time::Duration;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: *const c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        static kCFBooleanTrue: *const c_void;
    }

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: *const objc2_foundation::NSString;
    }

    #[link(name = "AVFAudio", kind = "framework")]
    extern "C" {}

    pub fn check_accessibility() -> PermissionStatus {
        unsafe {
            if AXIsProcessTrusted() {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Denied
            }
        }
    }

    pub fn request_accessibility() -> PermissionStatus {
        unsafe {
            let key = kAXTrustedCheckOptionPrompt;
            let value = kCFBooleanTrue;
            let keys: [*const c_void; 1] = [key];
            let values: [*const c_void; 1] = [value];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const _ as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const _ as *const c_void,
            );
            let trusted = AXIsProcessTrustedWithOptions(dict);
            CFRelease(dict);
            if trusted {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Denied
            }
        }
    }

    pub fn check_microphone() -> PermissionStatus {
        let status = if on_main_thread() {
            check_microphone_on_main()
        } else {
            let mut status = super::PermissionStatus::Unknown;
            dispatch2::DispatchQueue::main().exec_sync(|| {
                status = check_microphone_on_main();
            });
            status
        };
        remember_microphone_grant(status)
    }

    fn on_main_thread() -> bool {
        unsafe { libc::pthread_main_np() != 0 }
    }

    fn check_microphone_on_main() -> super::PermissionStatus {
        let audio_app = check_microphone_via_avaudio_application();
        if audio_app == Some(super::PermissionStatus::Granted) {
            return super::PermissionStatus::Granted;
        }
        let capture = check_microphone_via_avcapture_device();
        super::resolve_microphone_permission(audio_app, capture)
    }

    fn remember_microphone_grant(status: super::PermissionStatus) -> super::PermissionStatus {
        use std::sync::atomic::{AtomicBool, Ordering};
        static GRANTED: AtomicBool = AtomicBool::new(false);
        let (granted, status) =
            super::prefer_known_microphone_grant(GRANTED.load(Ordering::Relaxed), status);
        GRANTED.store(granted, Ordering::Relaxed);
        status
    }

    pub fn request_microphone() -> PermissionStatus {
        let before = check_microphone();
        if before == super::PermissionStatus::Granted {
            return super::PermissionStatus::Granted;
        }
        let requested = request_microphone_via_avaudio_application()
            .unwrap_or_else(request_microphone_via_avcapture_device);
        let reread = check_microphone();
        super::microphone_status_after_request(before, requested, reread)
    }

    fn check_microphone_via_avaudio_application() -> Option<PermissionStatus> {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject};

        let cls = AnyClass::get("AVAudioApplication")?;
        let shared: *mut AnyObject = unsafe { msg_send![cls, sharedInstance] };
        if shared.is_null() {
            log::warn!("[mic] AVAudioApplication sharedInstance returned null");
            return None;
        }
        let perm: i64 = unsafe { msg_send![shared, recordPermission] };
        let mapped = super::map_record_permission(perm);
        log::info!(
            "[mic] AVAudioApplication.recordPermission raw=0x{:x} ({}) → {:?}",
            perm,
            perm,
            mapped
        );
        Some(mapped)
    }

    fn request_microphone_via_avaudio_application() -> Option<PermissionStatus> {
        use block2::RcBlock;
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, Bool};

        let cls = AnyClass::get("AVAudioApplication")?;
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |granted: Bool| {
            let _ = tx.send(granted.as_bool());
        });

        log::info!("[mic] requesting via AVAudioApplication.requestRecordPermission");
        unsafe {
            let _: () = msg_send![
                cls,
                requestRecordPermissionWithCompletionHandler: &*block
            ];
        }

        let mapped = match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(true) => PermissionStatus::Granted,
            Ok(false) => PermissionStatus::Denied,
            Err(err) => {
                log::warn!("[mic] AVAudioApplication request timeout/error: {err}");
                check_microphone_via_avaudio_application().unwrap_or(PermissionStatus::Unknown)
            }
        };
        log::info!(
            "[mic] AVAudioApplication.requestRecordPermission → {:?}",
            mapped
        );
        Some(mapped)
    }

    fn check_microphone_via_avcapture_device() -> PermissionStatus {
        use objc2::msg_send;
        use objc2::runtime::AnyClass;

        let cls = match AnyClass::get("AVCaptureDevice") {
            Some(c) => c,
            None => return PermissionStatus::Unknown,
        };
        let status: i64 =
            unsafe { msg_send![cls, authorizationStatusForMediaType: AVMediaTypeAudio] };
        let mapped = super::map_capture_authorization(status);
        log::info!(
            "[mic] AVCaptureDevice.authStatus raw={} → {:?}",
            status,
            mapped
        );
        mapped
    }

    fn request_microphone_via_avcapture_device() -> PermissionStatus {
        use block2::RcBlock;
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, Bool};

        let cls = match AnyClass::get("AVCaptureDevice") {
            Some(c) => c,
            None => return PermissionStatus::Unknown,
        };
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |granted: Bool| {
            let _ = tx.send(granted.as_bool());
        });

        log::info!("[mic] requesting via AVCaptureDevice.requestAccessForMediaType");
        unsafe {
            let _: () = msg_send![
                cls,
                requestAccessForMediaType: AVMediaTypeAudio
                completionHandler: &*block
            ];
        }

        let mapped = match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(true) => PermissionStatus::Granted,
            Ok(false) => PermissionStatus::Denied,
            Err(err) => {
                log::warn!("[mic] AVCaptureDevice request timeout/error: {err}");
                check_microphone_via_avcapture_device()
            }
        };
        log::info!("[mic] AVCaptureDevice.requestAccess → {:?}", mapped);
        mapped
    }

    #[cfg(test)]
    #[test]
    fn capture_device_accepts_the_audio_media_type() {
        let _ = check_microphone_via_avcapture_device();
    }
}

pub use platform::{
    check_accessibility, check_microphone, request_accessibility, request_microphone,
};

#[cfg(test)]
mod tests {
    use super::*;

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
            PermissionStatus::Unknown
        );
        assert_eq!(map_record_permission(3), PermissionStatus::Unknown);
    }

    #[test]
    fn capture_authorization_maps_authorized_to_granted() {
        assert_eq!(map_capture_authorization(3), PermissionStatus::Granted);
        assert_eq!(map_capture_authorization(2), PermissionStatus::Denied);
        assert_eq!(map_capture_authorization(1), PermissionStatus::Restricted);
        assert_eq!(map_capture_authorization(0), PermissionStatus::Unknown);
    }

    #[test]
    fn an_undetermined_reread_keeps_a_grant_from_earlier_in_the_process() {
        assert_eq!(
            prefer_known_microphone_grant(true, PermissionStatus::Unknown),
            (true, PermissionStatus::Granted)
        );
        assert_eq!(
            prefer_known_microphone_grant(false, PermissionStatus::Unknown),
            (false, PermissionStatus::Unknown)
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
                Some(PermissionStatus::Unknown),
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
                Some(PermissionStatus::Unknown),
                PermissionStatus::Denied
            ),
            PermissionStatus::Denied
        );
    }

    #[test]
    fn re_request_keeps_an_already_granted_microphone() {
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::Granted,
                PermissionStatus::Denied,
                PermissionStatus::Unknown
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::Unknown,
                PermissionStatus::Denied,
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            microphone_status_after_request(
                PermissionStatus::Unknown,
                PermissionStatus::Denied,
                PermissionStatus::Denied
            ),
            PermissionStatus::Denied
        );
    }
}
