use std::ffi::c_void;

#[repr(C)]
pub struct OpaqueCgEvent(c_void);
// SAFETY: NSEvent's public signature uses an opaque __CGEvent pointer.
unsafe impl objc2::encode::RefEncode for OpaqueCgEvent {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
}
pub type CgEventRef = *mut OpaqueCgEvent;

#[repr(C)]
pub struct OpaqueCgEventSource(c_void);
pub type CgEventSourceRef = *mut OpaqueCgEventSource;

#[repr(C)]
pub struct OpaqueCfMachPort(c_void);
pub type CfMachPortRef = *mut OpaqueCfMachPort;

#[repr(C)]
pub struct OpaqueCfRunLoop(c_void);
pub type CfRunLoopRef = *mut OpaqueCfRunLoop;

#[repr(C)]
pub struct OpaqueCfRunLoopSource(c_void);
pub type CfRunLoopSourceRef = *mut OpaqueCfRunLoopSource;

pub type CfStringRef = *const c_void;
pub type CfAllocatorRef = *const c_void;

pub type CgEventMask = u64;
pub type CgEventType = u32;
pub type CgEventTapLocation = u32;
pub type CgEventTapPlacement = u32;
pub type CgEventTapOptions = u32;
pub type CgEventField = u32;
pub type CgEventFlags = u64;
pub type CgEventSourceStateId = i32;
pub type CgKeyCode = u16;

pub type CgEventTapCallBack = extern "C" fn(
    proxy: *mut c_void,
    event_type: CgEventType,
    event: CgEventRef,
    user_info: *mut c_void,
) -> CgEventRef;

/// Do not invoke the event-tap authorization path during passive startup.
/// Creates an active event tap only when accessibility access is granted.
///
/// # Safety
/// The callback must accept `context` and the caller must keep that context
/// alive until the returned port is invalidated.
pub unsafe fn create_active_tap(
    location: CgEventTapLocation,
    mask: CgEventMask,
    callback: CgEventTapCallBack,
    context: *mut c_void,
) -> CfMachPortRef {
    if crate::permissions::check_accessibility() != openless_core::PermissionState::Granted {
        return std::ptr::null_mut();
    }
    // SAFETY: caller keeps context alive for the tap's lifetime. Active
    // taps use the head insertion point and the default (modifiable) option.
    unsafe { CGEventTapCreate(location, 0, 0, mask, callback, context) }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGEventSourceCreate(state_id: CgEventSourceStateId) -> CgEventSourceRef;
    pub fn CGEventSourceFlagsState(state_id: CgEventSourceStateId) -> CgEventFlags;
    pub fn CGEventSourceKeyState(state: CgEventSourceStateId, key: CgKeyCode) -> bool;
    fn CGEventTapCreate(
        tap: CgEventTapLocation,
        place: CgEventTapPlacement,
        options: CgEventTapOptions,
        events_of_interest: CgEventMask,
        callback: CgEventTapCallBack,
        user_info: *mut c_void,
    ) -> CfMachPortRef;
    pub fn CGEventTapEnable(tap: CfMachPortRef, enable: bool);
    pub fn CGEventGetIntegerValueField(event: CgEventRef, field: CgEventField) -> i64;
    pub fn CGEventGetFlags(event: CgEventRef) -> CgEventFlags;
    pub fn CGEventSetIntegerValueField(event: CgEventRef, field: CgEventField, value: i64);
    pub fn CGEventCreateKeyboardEvent(
        source: CgEventSourceRef,
        virtual_key: CgKeyCode,
        key_down: bool,
    ) -> CgEventRef;
    pub fn CGEventSetFlags(event: CgEventRef, flags: CgEventFlags);
    pub fn CGEventKeyboardSetUnicodeString(
        event: CgEventRef,
        string_length: usize,
        unicode_string: *const u16,
    );
    pub fn CGEventPost(tap: CgEventTapLocation, event: CgEventRef);
    pub fn CGEventPostToPid(pid: i32, event: CgEventRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub fn CFMachPortCreateRunLoopSource(
        allocator: CfAllocatorRef,
        port: CfMachPortRef,
        order: isize,
    ) -> CfRunLoopSourceRef;
    pub fn CFRunLoopGetCurrent() -> CfRunLoopRef;
    pub fn CFRunLoopAddSource(rl: CfRunLoopRef, source: CfRunLoopSourceRef, mode: CfStringRef);
    pub fn CFRunLoopRunInMode(mode: CfStringRef, seconds: f64, return_after_source: bool) -> i32;
    pub static kCFRunLoopDefaultMode: CfStringRef;
    pub fn CFRunLoopStop(rl: CfRunLoopRef);
    pub fn CFRunLoopRemoveSource(rl: CfRunLoopRef, source: CfRunLoopSourceRef, mode: CfStringRef);
    pub fn CFMachPortInvalidate(port: CfMachPortRef);
    pub fn CFRelease(value: *const c_void);
    pub static kCFRunLoopCommonModes: CfStringRef;
}
