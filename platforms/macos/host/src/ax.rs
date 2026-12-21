use core_foundation::runloop::CFRunLoopSourceRef;
use std::ffi::c_void;

type CFStringRef = *const c_void;
type CFTypeRef = *const c_void;
type CFTypeId = usize;
pub(crate) type AxError = i32;
pub(crate) type AxValueRef = *const c_void;

#[repr(C)]
pub(crate) struct OpaqueAxRef(c_void);
pub(crate) type AxUiElementRef = *mut OpaqueAxRef;

#[repr(C)]
pub(crate) struct OpaqueAxObserver(c_void);
pub(crate) type AxObserverRef = *mut OpaqueAxObserver;

type AxObserverCallback = unsafe extern "C" fn(
    observer: AxObserverRef,
    element: AxUiElementRef,
    notification: CFStringRef,
    refcon: *mut c_void,
);

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub(crate) fn AXIsProcessTrusted() -> bool;
    pub(crate) fn AXUIElementCreateSystemWide() -> AxUiElementRef;
    pub(crate) fn AXUIElementPerformAction(element: AxUiElementRef, action: CFStringRef)
        -> AxError;
    pub(crate) fn AXUIElementGetTypeID() -> CFTypeId;
    pub(crate) fn AXUIElementCreateApplication(pid: i32) -> AxUiElementRef;
    pub(crate) fn AXUIElementGetPid(element: AxUiElementRef, pid: *mut i32) -> AxError;
    pub(crate) fn AXObserverCreate(
        application: i32,
        callback: AxObserverCallback,
        observer: *mut AxObserverRef,
    ) -> AxError;
    pub(crate) fn AXObserverAddNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
        refcon: *mut c_void,
    ) -> AxError;
    pub(crate) fn AXObserverRemoveNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
    ) -> AxError;
    pub(crate) fn AXObserverGetRunLoopSource(observer: AxObserverRef) -> CFRunLoopSourceRef;
    pub(crate) fn AXUIElementSetMessagingTimeout(element: AxUiElementRef, timeout: f32) -> AxError;
    pub(crate) fn AXUIElementCopyAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub(crate) fn AXUIElementSetAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AxError;
    pub(crate) fn AXUIElementIsAttributeSettable(
        element: AxUiElementRef,
        attribute: CFStringRef,
        settable: *mut u8,
    ) -> AxError;
    pub(crate) fn AXUIElementCopyParameterizedAttributeValue(
        element: AxUiElementRef,
        parameterized_attribute: CFStringRef,
        parameter: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub(crate) fn AXValueGetValue(value: AxValueRef, value_type: i32, out: *mut c_void) -> u8;
    pub(crate) fn AXValueGetTypeID() -> CFTypeId;
    pub(crate) fn AXValueGetType(value: AxValueRef) -> i32;
    pub(crate) fn AXValueCreate(value_type: i32, value_ptr: *const c_void) -> AxValueRef;
}
