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
    capture: Option<PermissionStatus>,
) -> PermissionStatus {
    // NotDetermined is an authoritative decision to prompt, including after
    // a privacy reset. Only fall back when the capture API itself is missing.
    capture
        .or_else(audio_app)
        .unwrap_or(PermissionStatus::Unknown)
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
    use super::{auto_reset_dispatch, reset_plan_for, run_reset_plan, PermissionStatus, Prompt};
    use block2::RcBlock;
    use core_foundation::{base::TCFType, string::CFString};
    use dispatch2::DispatchQueue;
    use objc2::{
        msg_send,
        runtime::{AnyClass, AnyObject, Bool},
    };
    use std::ffi::{c_char, c_void, CString};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn openless_accessibility_allows(bundle: *const c_void) -> bool;
        fn openless_observe_app_access() -> bool;
        fn openless_prepare_access_request() -> bool;
        fn openless_app_access_scopes_available() -> bool;
    }

    // Narrow C ABI of `accessibility.m`. Every buffer helper writes a
    // NUL-terminated string and refuses to truncate; 1 means success.
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        /// 0 = untrusted, 1 = global grant, 2 = macOS 27.3 scoped grant only.
        fn openless_ax_grant_state() -> i32;
        fn openless_current_cdhash_hex(out_buf: *mut c_char, out_cap: usize) -> i32;
        fn openless_ax_own_bundle_identifier(out_buf: *mut c_char, out_cap: usize) -> i32;
        fn openless_ax_stored_trusted_cdhash(out_buf: *mut c_char, out_cap: usize) -> i32;
        fn openless_ax_note_reset_attempt_cdhash(cdhash: *const c_char);
        fn openless_ax_stored_reset_attempt_cdhash(out_buf: *mut c_char, out_cap: usize) -> i32;
        fn openless_ax_other_instance_running() -> bool;
    }

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: *const objc2_foundation::NSString;
    }

    #[link(name = "AVFAudio", kind = "framework")]
    extern "C" {}

    /// Global ("all applications") AX trust for snapshots and tap setup.
    /// Non-blocking, never prompts, never resets TCC: it runs on every
    /// permission snapshot. A macOS 27.3 per-target scoped grant reports
    /// `Restricted` so it can never be mistaken for global listening rights.
    pub fn check_accessibility() -> PermissionStatus {
        super::grant_state_to_status(unsafe { openless_ax_grant_state() })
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
        // A stale ad-hoc authorization is evaluated (and reset on a worker
        // when eligible) before the official prompt. Both are click-driven;
        // the snapshot path never reaches here.
        begin_auto_reset_if_stale();
        unsafe {
            if openless_observe_app_access() {
                return PermissionStatus::Granted;
            }
            if openless_prepare_access_request() {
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
        fn CGRequestListenEventAccess() -> bool;
        fn CGRequestPostEventAccess() -> bool;
    }

    /// Prompts for Input Monitoring. Only an explicit permission button calls
    /// this; startup and background code must not.
    pub fn request_input_monitoring() -> bool {
        let accepted = unsafe { CGRequestListenEventAccess() };
        super::event_access_after_request(accepted, unsafe { CGPreflightListenEventAccess() })
    }

    /// Prompts for the right to post (synthesize) events. Click-driven only.
    pub fn request_post_event_access() -> bool {
        let accepted = unsafe { CGRequestPostEventAccess() };
        super::event_access_after_request(accepted, unsafe { CGPreflightPostEventAccess() })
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

    fn check_microphone_via_avcapture_device() -> Option<PermissionStatus> {
        let cls = AnyClass::get("AVCaptureDevice")?;
        let status: i64 =
            unsafe { msg_send![cls, authorizationStatusForMediaType: AVMediaTypeAudio] };
        Some(super::map_capture_authorization(status))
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

    /// The current ad-hoc signature fingerprint. `None` when the binary is
    /// unsigned or Security refuses the query; tests inject hashes instead of
    /// relying on the real process signature.
    pub fn current_cdhash_hex() -> Option<String> {
        fill_c_string(|out, cap| unsafe { openless_current_cdhash_hex(out, cap) })
    }

    fn fill_c_string(fill: impl FnOnce(*mut c_char, usize) -> i32) -> Option<String> {
        let mut buffer = [0u8; 128];
        if fill(buffer.as_mut_ptr().cast(), buffer.len()) != 1 {
            return None;
        }
        let end = buffer.iter().position(|&byte| byte == 0)?;
        let value = std::str::from_utf8(&buffer[..end]).ok()?;
        (!value.is_empty()).then(|| value.to_owned())
    }

    fn own_bundle_id() -> Option<String> {
        fill_c_string(|out, cap| unsafe { openless_ax_own_bundle_identifier(out, cap) })
    }

    fn stored_trusted_cdhash() -> Option<String> {
        fill_c_string(|out, cap| unsafe { openless_ax_stored_trusted_cdhash(out, cap) })
    }

    fn stored_reset_attempt_cdhash() -> Option<String> {
        fill_c_string(|out, cap| unsafe { openless_ax_stored_reset_attempt_cdhash(out, cap) })
    }

    fn note_reset_attempt_cdhash(cdhash: &str) {
        let Ok(text) = CString::new(cdhash) else {
            return;
        };
        unsafe { openless_ax_note_reset_attempt_cdhash(text.as_ptr()) }
    }

    fn other_instance_running() -> bool {
        unsafe { openless_ax_other_instance_running() }
    }

    /// One reset at a time across the automatic and manual paths.
    static RESET_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

    struct ResetFlight;

    impl ResetFlight {
        fn claim() -> Option<Self> {
            RESET_IN_FLIGHT
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
                .then_some(Self)
        }
    }

    impl Drop for ResetFlight {
        fn drop(&mut self) {
            RESET_IN_FLIGHT.store(false, Ordering::Release);
        }
    }

    fn launch_reset_worker(manual: bool, before_spawn: impl FnOnce()) {
        let Some(flight) = ResetFlight::claim() else {
            return;
        };
        before_spawn();
        // The worker re-checks trust and running instances before touching
        // TCC; a blocking wait on the caller thread is never acceptable.
        std::thread::spawn(move || {
            let _flight = flight;
            run_reset_worker(manual);
        });
    }

    fn run_reset_worker(manual: bool) {
        let bundle = own_bundle_id().filter(|id| !id.is_empty());
        let scopes = has_scoped_access_settings();
        let plan = reset_plan_for(
            bundle.as_deref(),
            unsafe { openless_observe_app_access() },
            other_instance_running(),
            scopes,
        );
        if plan.is_empty() {
            // A live grant, another OpenLess instance or a missing bundle id
            // stops the reset. An explicit repair still raises the official
            // prompt so the click never lands silently.
            if manual {
                trigger_regrant_flow();
            }
            return;
        }
        if bundle.is_none() { return; }
        let mut runner = spawn_tccutil;
        if !run_reset_plan(&plan, &mut runner) {
            return;
        }
        trigger_regrant_flow();
    }

    /// Production executor: `/usr/bin/tccutil` with an argument vector. Never
    /// a shell string, never without a bundle id, never direct TCC.db access.
    fn spawn_tccutil(arguments: &[String]) -> bool {
        use std::process::{Command, Stdio};
        Command::new("/usr/bin/tccutil")
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn trigger_regrant_flow() {
        if unsafe { openless_prepare_access_request() } {
            // Trusted again already; no prompt or redirect is needed.
            return;
        }
        let _ = crate::workspace::open_settings_pane_url(
            openless_core::SettingsPane::Accessibility,
            has_scoped_access_settings(),
        );
        invoke_auto_guide_hook();
    }

    /// Click-driven, non-blocking stale-grant check. Evaluates the pure rule
    /// and, when it fires, records the attempt placeholder before the worker
    /// starts so concurrent clicks cannot double-fire for one cdhash. Never
    /// called from `check_accessibility`.
    fn begin_auto_reset_if_stale() {
        let stored = stored_trusted_cdhash();
        let current = current_cdhash_hex();
        let attempted = stored_reset_attempt_cdhash();
        let mut dispatch = || {
            launch_reset_worker(false, || {
                if let Some(hash) = current.as_deref() {
                    note_reset_attempt_cdhash(hash);
                }
            });
        };
        auto_reset_dispatch(
            stored.as_deref(),
            current.as_deref(),
            unsafe { openless_observe_app_access() },
            other_instance_running(),
            attempted.as_deref(),
            &mut dispatch,
        );
    }

    /// Manual repair from the settings page. Skips the once-per-cdhash dedup
    /// (the user explicitly asked for a reset) but keeps the single-flight
    /// guard and every other safety precondition.
    pub fn repair_accessibility_grants() {
        launch_reset_worker(true, || {});
    }

    static AUTO_GUIDE_HOOK: Mutex<Option<fn()>> = Mutex::new(None);

    /// Installs the host-side frosted-guide callback used after an automatic
    /// reset. This crate never links the host panel symbols, so an unset hook
    /// is a silent no-op.
    pub fn install_auto_guide_hook(callback: fn()) {
        if let Ok(mut slot) = AUTO_GUIDE_HOOK.lock() {
            *slot = Some(callback);
        }
    }

    fn invoke_auto_guide_hook() {
        if let Ok(slot) = AUTO_GUIDE_HOOK.lock() {
            if let Some(callback) = *slot {
                callback();
            }
        }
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

/// A macOS 27.3 per-target scoped grant is neither a denial nor a global
/// grant: snapshots, the event tap and the UI need the distinction. 0 =
/// untrusted, 1 = global grant, 2 = scoped grant only.
pub(crate) fn grant_state_to_status(state: i32) -> PermissionStatus {
    match state {
        1 => PermissionStatus::Granted,
        2 => PermissionStatus::Restricted,
        _ => PermissionStatus::Denied,
    }
}

/// Decides whether a stale ad-hoc authorization should be cleared for the
/// current build. Pure rule; every input is supplied by the caller so the
/// matrix is testable without touching TCC:
/// - a stored hash only exists after a previous trusted run and must differ
///   from the current hash (ad-hoc re-signs change the cdhash),
/// - the process must be untrusted right now, with no other OpenLess instance
///   running,
/// - one automatic attempt per cdhash, remembered by the caller.
pub(crate) fn should_auto_reset_ax(
    stored_trusted_hash: Option<&str>,
    current_hash: Option<&str>,
    now_trusted: bool,
    other_instance_running: bool,
    already_attempted_for_hash: bool,
) -> bool {
    let Some(stored) = stored_trusted_hash.filter(|hash| !hash.is_empty()) else {
        return false;
    };
    let Some(current) = current_hash.filter(|hash| !hash.is_empty()) else {
        return false;
    };
    stored != current && !now_trusted && !other_instance_running && !already_attempted_for_hash
}

/// The exact `tccutil` invocations for clearing this build's grants. An empty
/// bundle id yields an empty plan: a bare `reset Accessibility` without a
/// bundle id would wipe every app's grants and is never allowed.
fn tcc_reset_argument_plan(bundle_id: &str, scopes_available: bool) -> Vec<Vec<String>> {
    let mut plan = Vec::new();
    if bundle_id.is_empty() {
        return plan;
    }
    plan.push(vec![
        "reset".to_owned(),
        "Accessibility".to_owned(),
        bundle_id.to_owned(),
    ]);
    if scopes_available {
        plan.push(vec![
            "reset".to_owned(),
            "AccessibilityPerTarget".to_owned(),
            bundle_id.to_owned(),
        ]);
    }
    plan
}

/// Preconditions every reset shares, automatic and manual. A live grant or a
/// second running instance always wins; an unknown bundle id refuses.
fn reset_plan_for(
    bundle_id: Option<&str>,
    now_trusted: bool,
    other_instance: bool,
    scopes_available: bool,
) -> Vec<Vec<String>> {
    if now_trusted || other_instance {
        return Vec::new();
    }
    match bundle_id {
        Some(id) if !id.is_empty() => tcc_reset_argument_plan(id, scopes_available),
        _ => Vec::new(),
    }
}

type ResetRunner<'a> = dyn FnMut(&[String]) -> bool + 'a;

/// Runs every planned reset in order. A single failed command aborts the plan
/// so a half-cleared state is never mistaken for a clean slate.
fn run_reset_plan(plan: &[Vec<String>], runner: &mut ResetRunner<'_>) -> bool {
    plan.iter().all(|arguments| runner(arguments))
}

/// Single decision point for the automatic reset: evaluates the rule and
/// invokes `spawn` at most once. Tests inject `spawn` to assert that a
/// non-firing rule never reaches the executor.
fn auto_reset_dispatch(
    stored_trusted_hash: Option<&str>,
    current_hash: Option<&str>,
    now_trusted: bool,
    other_instance_running: bool,
    attempted_hash: Option<&str>,
    spawn: &mut dyn FnMut(),
) -> bool {
    let already_attempted_for_hash = matches!(
        (current_hash, attempted_hash),
        (Some(current), Some(attempted)) if attempted == current
    );
    let fire = should_auto_reset_ax(
        stored_trusted_hash,
        current_hash,
        now_trusted,
        other_instance_running,
        already_attempted_for_hash,
    );
    if fire {
        spawn();
    }
    fire
}

/// A prompt is only worth raising when either the request itself was accepted
/// or the preflight already reports access.
pub(crate) fn event_access_after_request(request_accepted: bool, preflight_granted: bool) -> bool {
    request_accepted || preflight_granted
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
    fn capture_decisions_including_privacy_reset_override_stale_audio_grants() {
        use PermissionStatus::*;
        for decision in [Granted, Denied, Restricted, Unknown] {
            assert_eq!(
                resolve_microphone_permission(
                    || panic!("unnecessary audio initialization"),
                    Some(decision),
                ),
                decision
            );
            for previous in [Granted, Denied, Unknown] {
                assert_eq!(
                    resolve_microphone_permission(|| Some(previous), Some(decision)),
                    decision,
                );
            }
        }
    }

    #[test]
    fn audio_application_is_only_used_when_capture_api_is_unavailable() {
        use PermissionStatus::*;
        assert_eq!(
            resolve_microphone_permission(|| Some(Granted), None),
            Granted
        );
        assert_eq!(resolve_microphone_permission(|| Some(Denied), None), Denied);
        assert_eq!(resolve_microphone_permission(|| None, None), Unknown);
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

    #[test]
    fn grant_state_maps_scoped_grants_to_restricted() {
        use PermissionStatus::*;
        assert_eq!(grant_state_to_status(1), Granted);
        assert_eq!(grant_state_to_status(2), Restricted);
        assert_eq!(grant_state_to_status(0), Denied);
        assert_eq!(grant_state_to_status(-1), Denied);
    }

    #[test]
    fn should_auto_reset_ax_full_truth_matrix() {
        const STALE: Option<&str> = Some("old-hash");
        const LIVE: Option<&str> = Some("new-hash");
        // The one firing combination.
        assert!(should_auto_reset_ax(STALE, LIVE, false, false, false));
        // Stored hash must exist, be non-empty and differ from the current one.
        assert!(!should_auto_reset_ax(None, LIVE, false, false, false));
        assert!(!should_auto_reset_ax(Some(""), LIVE, false, false, false));
        assert!(!should_auto_reset_ax(STALE, None, false, false, false));
        assert!(!should_auto_reset_ax(STALE, Some(""), false, false, false));
        assert!(!should_auto_reset_ax(LIVE, LIVE, false, false, false));
        // Every guard must hold.
        assert!(!should_auto_reset_ax(STALE, LIVE, true, false, false));
        assert!(!should_auto_reset_ax(STALE, LIVE, false, true, false));
        assert!(!should_auto_reset_ax(STALE, LIVE, false, false, true));
    }

    #[test]
    fn tcc_reset_plan_always_scopes_to_our_bundle() {
        const BUNDLE: &str = "com.openless.app";
        let legacy = tcc_reset_argument_plan(BUNDLE, false);
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0], vec!["reset", "Accessibility", BUNDLE]);

        let scoped = tcc_reset_argument_plan(BUNDLE, true);
        assert_eq!(scoped.len(), 2);
        assert_eq!(scoped[0], vec!["reset", "Accessibility", BUNDLE]);
        assert_eq!(scoped[1], vec!["reset", "AccessibilityPerTarget", BUNDLE]);

        // An empty bundle refuses: no bare service-wide reset, ever.
        assert!(tcc_reset_argument_plan("", false).is_empty());
        assert!(tcc_reset_argument_plan("", true).is_empty());

        for plan in [&legacy, &scoped] {
            for command in plan {
                assert_eq!(command.first().map(String::as_str), Some("reset"));
                assert_eq!(command.len(), 3, "a 2-element command would be a bare reset");
                assert_eq!(command.last().map(String::as_str), Some(BUNDLE));
            }
        }
    }

    #[test]
    fn reset_plan_refuses_trusted_processes_and_foreign_bundles() {
        const BUNDLE: &str = "com.openless.app";
        assert!(reset_plan_for(Some(BUNDLE), true, false, true).is_empty());
        assert!(reset_plan_for(Some(BUNDLE), false, true, true).is_empty());
        assert!(reset_plan_for(None, false, false, true).is_empty());
        assert!(reset_plan_for(Some(""), false, false, true).is_empty());
        assert_eq!(
            reset_plan_for(Some(BUNDLE), false, false, false),
            tcc_reset_argument_plan(BUNDLE, false)
        );
    }

    #[test]
    fn fake_runner_sees_the_exact_planned_commands() {
        const BUNDLE: &str = "com.openless.app";
        let mut seen: Vec<Vec<String>> = Vec::new();
        let mut runner = |arguments: &[String]| {
            seen.push(arguments.to_vec());
            true
        };
        let plan = reset_plan_for(Some(BUNDLE), false, false, true);
        assert!(run_reset_plan(&plan, &mut runner));
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|command| command.contains(&BUNDLE.to_owned())));
        assert!(seen[0][1] == "Accessibility" && seen[1][1] == "AccessibilityPerTarget");

        // A failing command aborts the remaining plan.
        let mut aborted = |arguments: &[String]| arguments[1] != "AccessibilityPerTarget";
        assert!(!run_reset_plan(&plan, &mut aborted));
    }

    #[test]
    fn dispatch_spawns_only_when_the_rule_fires() {
        let spawns = std::cell::Cell::new(0);
        let mut spawn = || spawns.set(spawns.get() + 1);
        assert!(!auto_reset_dispatch(Some("old"), Some("new"), true, false, None, &mut spawn));
        assert_eq!(spawns.get(), 0, "a non-firing rule must reach the executor zero times");
        assert!(!auto_reset_dispatch(None, Some("new"), false, false, None, &mut spawn));
        assert!(!auto_reset_dispatch(Some("old"), Some("new"), false, true, None, &mut spawn));
        assert!(!auto_reset_dispatch(Some("old"), Some("new"), false, false, Some("new"), &mut spawn));
        assert_eq!(spawns.get(), 0);
        assert!(auto_reset_dispatch(Some("old"), Some("new"), false, false, Some("old"), &mut spawn));
        assert_eq!(spawns.get(), 1, "a firing rule spawns exactly one worker");
    }

    #[test]
    fn listen_request_outcome_prefers_positive_signals() {
        assert!(event_access_after_request(true, false));
        assert!(event_access_after_request(false, true));
        assert!(event_access_after_request(true, true));
        assert!(!event_access_after_request(false, false));
    }
}
