pub use openless_core::PermissionState as PermissionStatus;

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

fn resolve_microphone_permission(
    audio_app: impl FnOnce() -> Option<PermissionStatus>,
    capture: PermissionStatus,
) -> PermissionStatus {
    // The capture API is authoritative for this session. An earlier process
    // grant must not mask revocation or a reset from System Settings.
    match capture {
        PermissionStatus::Unknown => audio_app().unwrap_or(PermissionStatus::Unknown),
        known => known,
    }
}

use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;

type Decision = Option<PermissionStatus>;
type Completion = watch::Sender<Decision>;

/// One outstanding system prompt per permission. A caller can go away while
/// the OS sheet remains open. Subsequent callers join the pending response.
/// A late reply can only reach the generation of receivers it belongs to.
struct Prompt(Mutex<Option<watch::Receiver<Decision>>>);

impl Prompt {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn subscribe(&self, launch: impl FnOnce(Completion)) -> watch::Receiver<Decision> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pending) = current.as_ref() {
            if pending.has_changed().is_ok() && pending.borrow().is_none() {
                return pending.clone();
            }
        }
        let (sender, receiver) = watch::channel(None);
        *current = Some(receiver.clone());
        drop(current);
        launch(sender);
        receiver
    }

    async fn request(&self, launch: impl FnOnce(Completion)) -> PermissionStatus {
        let mut receiver = self.subscribe(launch);
        let result = tokio::time::timeout(Duration::from_secs(60), receiver.changed()).await;
        if matches!(result, Ok(Ok(()))) {
            return (*receiver.borrow()).unwrap_or(PermissionStatus::Unknown);
        }
        // A caller timing out does not dismiss the OS sheet. Retain the
        // receiver while its sender is alive; subscribe() replaces closed or
        // completed generations, never an active request.
        PermissionStatus::Unknown
    }
}

fn map_speech_authorization(raw: i64) -> PermissionStatus {
    match raw {
        3 => PermissionStatus::Granted,
        2 => PermissionStatus::Restricted,
        1 => PermissionStatus::Denied,
        _ => PermissionStatus::Unknown,
    }
}

mod platform {
    use super::{PermissionStatus, Prompt};
    use crate::event_tap::CFRelease;
    use block2::RcBlock;
    use core_foundation::{base::TCFType, string::CFString};
    use dispatch2::DispatchQueue;
    use objc2::{
        msg_send,
        runtime::{AnyClass, AnyObject, Bool},
    };
    use std::ffi::c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn openless_accessibility_allows(bundle: *const c_void) -> bool;
        fn openless_observe_app_access() -> bool;
        fn openless_prepare_access_request();
        fn openless_app_access_scopes_available() -> bool;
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
            if openless_observe_app_access() {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Denied
            }
        }
    }

    pub fn has_scoped_access_settings() -> bool {
        unsafe { openless_app_access_scopes_available() }
    }

    /// A scoped grant can make AXIsProcessTrusted true without allowing this
    /// editor. An unknown bundle needs a system-wide grant. Never cache consent.
    pub fn accessibility_allows(bundle_id: Option<&str>) -> bool {
        let target = bundle_id.filter(|s| !s.is_empty()).map(CFString::new);
        let raw = target
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_concrete_TypeRef().cast());
        unsafe { openless_accessibility_allows(raw) }
    }

    pub fn can_post_events() -> bool {
        unsafe { CGPreflightPostEventAccess() }
    }

    pub fn request_accessibility() -> PermissionStatus {
        unsafe {
            if openless_observe_app_access() {
                return PermissionStatus::Granted;
            }
            openless_prepare_access_request();
            let key = kAXTrustedCheckOptionPrompt;
            let value = kCFBooleanTrue;
            let keys: [*const c_void; 1] = [key];
            let values: [*const c_void; 1] = [value];
            let dict = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const _,
                &kCFTypeDictionaryValueCallBacks as *const _,
            );
            if dict.is_null() {
                return PermissionStatus::Unknown;
            }
            let trusted = AXIsProcessTrustedWithOptions(dict);
            CFRelease(dict);
            if trusted {
                PermissionStatus::Granted
            } else {
                PermissionStatus::Denied
            }
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightListenEventAccess() -> bool;
        fn CGPreflightPostEventAccess() -> bool;
    }

    #[link(name = "Speech", kind = "framework")]
    extern "C" {}

    // An unavailable listen tap can coexist with a trusted AX process. This
    // result is only diagnostic and never substitutes for AX authorization.
    pub fn input_monitoring() -> PermissionStatus {
        if unsafe { CGPreflightListenEventAccess() } {
            PermissionStatus::Granted
        } else {
            PermissionStatus::Unknown
        }
    }

    /// Non-prompting, safe to call from the host's background queue.
    pub fn check_microphone() -> PermissionStatus {
        objc2::rc::autoreleasepool(|_| {
            let capture = check_microphone_via_avcapture_device();
            super::resolve_microphone_permission(check_microphone_via_avaudio_application, capture)
        })
    }

    fn check_microphone_via_avaudio_application() -> Option<PermissionStatus> {
        let cls = AnyClass::get("AVAudioApplication")?;
        let shared: *mut AnyObject = unsafe { msg_send![cls, sharedInstance] };
        if shared.is_null() {
            return None;
        }
        let permission: i64 = unsafe { msg_send![shared, recordPermission] };
        Some(super::map_record_permission(permission))
    }

    fn check_microphone_via_avcapture_device() -> PermissionStatus {
        let Some(cls) = AnyClass::get("AVCaptureDevice") else {
            return PermissionStatus::Unknown;
        };
        let status: i64 =
            unsafe { msg_send![cls, authorizationStatusForMediaType: AVMediaTypeAudio] };
        super::map_capture_authorization(status)
    }

    pub async fn request_microphone() -> PermissionStatus {
        static PROMPT: Prompt = Prompt::new();
        PROMPT
            .request(|reply| {
                DispatchQueue::main().exec_async(move || {
                    let current = check_microphone();
                    if current != PermissionStatus::Unknown {
                        let _ = reply.send(Some(current));
                        return;
                    }
                    let Some(cls) = AnyClass::get("AVCaptureDevice") else {
                        let _ = reply.send(Some(PermissionStatus::Unsupported));
                        return;
                    };
                    let block = RcBlock::new(move |granted: Bool| {
                        let _ = reply.send(Some(if granted.as_bool() {
                            PermissionStatus::Granted
                        } else {
                            PermissionStatus::Denied
                        }));
                    });
                    // SAFETY: AVFoundation copies the completion block. No borrowed
                    // state or caller-owned pointers cross the asynchronous boundary.
                    unsafe {
                        let _: () = msg_send![cls, requestAccessForMediaType: AVMediaTypeAudio
                        completionHandler: &*block];
                    }
                });
            })
            .await
    }

    pub fn speech_authorization() -> PermissionStatus {
        let Some(cls) = AnyClass::get("SFSpeechRecognizer") else {
            return PermissionStatus::Unsupported;
        };
        let status: i64 = unsafe { msg_send![cls, authorizationStatus] };
        super::map_speech_authorization(status)
    }

    pub async fn request_speech() -> PermissionStatus {
        static PROMPT: Prompt = Prompt::new();
        PROMPT
            .request(|reply| {
                DispatchQueue::main().exec_async(move || {
                    let status = speech_authorization();
                    if status != PermissionStatus::Unknown {
                        let _ = reply.send(Some(status));
                        return;
                    }
                    let Some(cls) = AnyClass::get("SFSpeechRecognizer") else {
                        let _ = reply.send(Some(PermissionStatus::Unsupported));
                        return;
                    };
                    let block = RcBlock::new(move |raw: i64| {
                        let _ = reply.send(Some(super::map_speech_authorization(raw)));
                    });
                    // SAFETY: SFSpeechRecognizer copies a void (^)(NSInteger) block.
                    unsafe {
                        let _: () = msg_send![cls, requestAuthorization: &*block];
                    }
                });
            })
            .await
    }

    #[cfg(test)]
    #[test]
    fn capture_device_accepts_the_audio_media_type() {
        let _ = check_microphone_via_avcapture_device();
    }
}

/// Creating an event tap may fail for reasons other than a TCC denial.
pub fn event_tap_failure(
    accessibility: PermissionStatus,
    monitoring: PermissionStatus,
) -> (&'static str, &'static str) {
    if accessibility != PermissionStatus::Granted {
        (
            "accessibility_denied",
            "请在系统设置中允许 OpenLess 使用辅助功能",
        )
    } else if monitoring != PermissionStatus::Granted {
        (
            "input_monitoring_unconfirmed",
            "辅助功能已授权，请检查系统设置中的输入监控权限",
        )
    } else {
        ("event_tap_unavailable", "系统暂时无法启动键盘监听，请重试")
    }
}

pub use platform::*;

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
    fn known_capture_decisions_skip_audio_application_initialization() {
        use PermissionStatus::*;
        for decision in [Granted, Denied, Restricted] {
            assert_eq!(
                resolve_microphone_permission(
                    || panic!("unnecessary audio initialization"),
                    decision
                ),
                decision
            );
        }
        assert_eq!(
            resolve_microphone_permission(|| Some(Granted), Unknown),
            Granted
        );
        assert_eq!(
            resolve_microphone_permission(|| Some(Unknown), Unknown),
            Unknown
        );
    }

    #[test]
    fn capture_revocation_overrides_an_obsolete_record_grant() {
        for decision in [PermissionStatus::Denied, PermissionStatus::Restricted] {
            assert_eq!(
                resolve_microphone_permission(|| Some(PermissionStatus::Granted), decision),
                decision
            );
        }
        assert_eq!(
            resolve_microphone_permission(|| None, PermissionStatus::Unknown),
            PermissionStatus::Unknown
        );
    }

    #[test]
    fn granted_capture_status_is_not_hidden_by_record_permission() {
        assert_eq!(
            resolve_microphone_permission(
                || Some(PermissionStatus::Unknown),
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(
                || Some(PermissionStatus::Denied),
                PermissionStatus::Granted
            ),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(|| None, PermissionStatus::Granted),
            PermissionStatus::Granted
        );
        assert_eq!(
            resolve_microphone_permission(
                || Some(PermissionStatus::Unknown),
                PermissionStatus::Denied
            ),
            PermissionStatus::Denied
        );
    }

    #[test]
    fn a_failed_tap_does_not_announce_a_false_accessibility_denial() {
        use PermissionStatus::*;
        assert_eq!(
            event_tap_failure(Granted, Granted).0,
            "event_tap_unavailable"
        );
        assert_eq!(
            event_tap_failure(Granted, Unknown).0,
            "input_monitoring_unconfirmed"
        );
        assert_eq!(event_tap_failure(Denied, Granted).0, "accessibility_denied");
    }

    #[test]
    fn speech_and_capture_have_different_numeric_denial_codes() {
        assert_eq!(map_speech_authorization(1), PermissionStatus::Denied);
        assert_eq!(map_speech_authorization(2), PermissionStatus::Restricted);
        assert_eq!(map_speech_authorization(3), PermissionStatus::Granted);
        assert_eq!(map_speech_authorization(0), PermissionStatus::Unknown);
    }

    #[tokio::test]
    async fn multiple_waiters_share_one_request_and_cancellation_is_local() {
        let prompt = Prompt::new();
        let mut reply = None;
        let first = prompt.subscribe(|tx| reply = Some(tx));
        let mut second = prompt.subscribe(|_| panic!("duplicate prompt"));
        drop(first);
        reply.unwrap().send(Some(PermissionStatus::Denied)).unwrap();
        second.changed().await.unwrap();
        assert_eq!(*second.borrow(), Some(PermissionStatus::Denied));
        assert_eq!(
            prompt
                .request(|tx| {
                    tx.send(Some(PermissionStatus::Granted)).unwrap();
                })
                .await,
            PermissionStatus::Granted
        );
        assert_eq!(prompt.request(drop).await, PermissionStatus::Unknown);
    }
}
