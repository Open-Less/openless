use std::ffi::c_void;

#[repr(C)]
pub(crate) struct OpaqueCgEvent(c_void);
// SAFETY: NSEvent's public signature uses an opaque __CGEvent pointer.
unsafe impl objc2::encode::RefEncode for OpaqueCgEvent {
    const ENCODING_REF: objc2::encode::Encoding =
        objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
}
pub(crate) type CgEventRef = *mut OpaqueCgEvent;

#[repr(C)]
pub(crate) struct OpaqueCgEventSource(c_void);
pub(crate) type CgEventSourceRef = *mut OpaqueCgEventSource;

#[repr(C)]
pub(crate) struct OpaqueCfMachPort(c_void);
pub(crate) type CfMachPortRef = *mut OpaqueCfMachPort;

#[repr(C)]
pub(crate) struct OpaqueCfRunLoop(c_void);
pub(crate) type CfRunLoopRef = *mut OpaqueCfRunLoop;

#[repr(C)]
pub(crate) struct OpaqueCfRunLoopSource(c_void);
pub(crate) type CfRunLoopSourceRef = *mut OpaqueCfRunLoopSource;

pub(crate) type CfStringRef = *const c_void;
pub(crate) type CfAllocatorRef = *const c_void;

pub(crate) type CgEventMask = u64;
pub(crate) type CgEventType = u32;
pub(crate) type CgEventTapLocation = u32;
pub(crate) type CgEventTapPlacement = u32;
pub(crate) type CgEventTapOptions = u32;
pub(crate) type CgEventField = u32;
pub(crate) type CgEventFlags = u64;
pub(crate) type CgEventSourceStateId = i32;
pub(crate) type CgKeyCode = u16;

pub(crate) type CgEventTapCallBack = extern "C" fn(
    proxy: *mut c_void,
    event_type: CgEventType,
    event: CgEventRef,
    user_info: *mut c_void,
) -> CgEventRef;

/// Do not invoke the event-tap authorization path during passive startup.
/// The caller owns the context until it invalidates the returned port.
pub(crate) unsafe fn create_active_tap(
    location: CgEventTapLocation,
    mask: CgEventMask,
    callback: CgEventTapCallBack,
    context: *mut c_void,
) -> CfMachPortRef {
    if openless_macos::permissions::check_accessibility() != openless_core::PermissionState::Granted
    {
        return std::ptr::null_mut();
    }
    // SAFETY: caller keeps context alive for the tap's lifetime. Active
    // taps use the head insertion point and the default (modifiable) option.
    unsafe { CGEventTapCreate(location, 0, 0, mask, callback, context) }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub(crate) fn CGEventSourceCreate(state_id: CgEventSourceStateId) -> CgEventSourceRef;
    pub(crate) fn CGEventSourceFlagsState(state_id: CgEventSourceStateId) -> CgEventFlags;
    pub(crate) fn CGEventSourceKeyState(state: CgEventSourceStateId, key: CgKeyCode) -> bool;
    fn CGEventTapCreate(
        tap: CgEventTapLocation,
        place: CgEventTapPlacement,
        options: CgEventTapOptions,
        events_of_interest: CgEventMask,
        callback: CgEventTapCallBack,
        user_info: *mut c_void,
    ) -> CfMachPortRef;
    pub(crate) fn CGEventTapEnable(tap: CfMachPortRef, enable: bool);
    pub(crate) fn CGEventGetIntegerValueField(event: CgEventRef, field: CgEventField) -> i64;
    pub(crate) fn CGEventGetFlags(event: CgEventRef) -> CgEventFlags;
    #[cfg(test)]
    pub(crate) fn CGEventSetIntegerValueField(event: CgEventRef, field: CgEventField, value: i64);
    pub(crate) fn CGEventCreateKeyboardEvent(
        source: CgEventSourceRef,
        virtual_key: CgKeyCode,
        key_down: bool,
    ) -> CgEventRef;
    pub(crate) fn CGEventSetFlags(event: CgEventRef, flags: CgEventFlags);
    pub(crate) fn CGEventKeyboardSetUnicodeString(
        event: CgEventRef,
        string_length: usize,
        unicode_string: *const u16,
    );
    pub(crate) fn CGEventPost(tap: CgEventTapLocation, event: CgEventRef);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub(crate) fn CFMachPortCreateRunLoopSource(
        allocator: CfAllocatorRef,
        port: CfMachPortRef,
        order: isize,
    ) -> CfRunLoopSourceRef;
    pub(crate) fn CFRunLoopGetCurrent() -> CfRunLoopRef;
    pub(crate) fn CFRunLoopAddSource(
        rl: CfRunLoopRef,
        source: CfRunLoopSourceRef,
        mode: CfStringRef,
    );
    pub(crate) fn CFRunLoopRun();
    pub(crate) fn CFRunLoopRunInMode(
        mode: CfStringRef,
        seconds: f64,
        return_after_source: bool,
    ) -> i32;
    pub(crate) static kCFRunLoopDefaultMode: CfStringRef;
    pub(crate) fn CFRunLoopStop(rl: CfRunLoopRef);
    pub(crate) fn CFRunLoopRemoveSource(
        rl: CfRunLoopRef,
        source: CfRunLoopSourceRef,
        mode: CfStringRef,
    );
    pub(crate) fn CFMachPortInvalidate(port: CfMachPortRef);
    pub(crate) fn CFRelease(value: *const c_void);
    pub(crate) static kCFRunLoopCommonModes: CfStringRef;
}
