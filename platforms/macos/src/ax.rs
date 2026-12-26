use core_foundation::runloop::CFRunLoopSourceRef;
use std::ffi::c_void;

type CFStringRef = *const c_void;
type CFTypeRef = *const c_void;
type CFTypeId = usize;
pub type AxError = i32;
pub type AxValueRef = *const c_void;

#[repr(C)]
pub struct OpaqueAxRef(c_void);
pub type AxUiElementRef = *mut OpaqueAxRef;

#[repr(C)]
pub struct OpaqueAxObserver(c_void);
pub type AxObserverRef = *mut OpaqueAxObserver;

type AxObserverCallback = unsafe extern "C" fn(
    observer: AxObserverRef,
    element: AxUiElementRef,
    notification: CFStringRef,
    refcon: *mut c_void,
);

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub fn AXIsProcessTrusted() -> bool;
    pub fn AXUIElementCreateSystemWide() -> AxUiElementRef;
    pub fn AXUIElementPerformAction(element: AxUiElementRef, action: CFStringRef) -> AxError;
    pub fn AXUIElementGetTypeID() -> CFTypeId;
    pub fn AXUIElementCreateApplication(pid: i32) -> AxUiElementRef;
    pub fn AXUIElementGetPid(element: AxUiElementRef, pid: *mut i32) -> AxError;
    pub fn AXObserverCreate(
        application: i32,
        callback: AxObserverCallback,
        observer: *mut AxObserverRef,
    ) -> AxError;
    pub fn AXObserverAddNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
        refcon: *mut c_void,
    ) -> AxError;
    pub fn AXObserverRemoveNotification(
        observer: AxObserverRef,
        element: AxUiElementRef,
        notification: CFStringRef,
    ) -> AxError;
    pub fn AXObserverGetRunLoopSource(observer: AxObserverRef) -> CFRunLoopSourceRef;
    pub fn AXUIElementSetMessagingTimeout(element: AxUiElementRef, timeout: f32) -> AxError;
    pub fn AXUIElementCopyAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub fn AXUIElementSetAttributeValue(
        element: AxUiElementRef,
        attribute: CFStringRef,
        value: CFTypeRef,
    ) -> AxError;
    pub fn AXUIElementIsAttributeSettable(
        element: AxUiElementRef,
        attribute: CFStringRef,
        settable: *mut u8,
    ) -> AxError;
    pub fn AXUIElementCopyParameterizedAttributeValue(
        element: AxUiElementRef,
        parameterized_attribute: CFStringRef,
        parameter: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> AxError;
    pub fn AXValueGetValue(value: AxValueRef, value_type: i32, out: *mut c_void) -> u8;
    pub fn AXValueGetTypeID() -> CFTypeId;
    pub fn AXValueGetType(value: AxValueRef) -> i32;
    pub fn AXValueCreate(value_type: i32, value_ptr: *const c_void) -> AxValueRef;
}
