//! Stable C ABI boundary for mobile adapters. Decoding is intentionally kept behind
//! the transaction host until each platform supplies a verified editor snapshot.
use std::ffi::{c_char, CStr, CString};

#[repr(C)]
pub struct OpenlessImeHandle {
    _private: u8,
}

#[cfg_attr(not(test), no_mangle)]
pub extern "C" fn openless_ime_abi_version() -> u32 {
    1
}

#[cfg_attr(not(test), no_mangle)]
pub extern "C" fn openless_ime_create() -> *mut OpenlessImeHandle {
    Box::into_raw(Box::new(OpenlessImeHandle { _private: 0 }))
}

#[cfg_attr(not(test), no_mangle)]
pub unsafe extern "C" fn openless_ime_destroy(handle: *mut OpenlessImeHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// Validates the versioned JSON envelope. Returns a newly allocated UTF-8 JSON string.
/// The caller releases it with `openless_ime_free_string`.
#[cfg_attr(not(test), no_mangle)]
pub unsafe extern "C" fn openless_ime_validate_json(
    handle: *const OpenlessImeHandle,
    request: *const c_char,
) -> *mut c_char {
    let result = if handle.is_null() || request.is_null() {
        r#"{"ok":false,"error":"invalid_handle"}"#.to_owned()
    } else {
        match CStr::from_ptr(request)
            .to_str()
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        {
            Some(v)
                if v.get("version").and_then(|x| x.as_u64()) == Some(1)
                    && v.get("session")
                        .and_then(|x| x.as_str())
                        .map(|x| !x.is_empty())
                        .unwrap_or(false)
                    && v.get("raw").and_then(|x| x.as_str()).is_some() =>
            {
                r#"{"ok":true,"version":1}"#.to_owned()
            }
            _ => r#"{"ok":false,"error":"invalid_request"}"#.to_owned(),
        }
    };
    CString::new(result).unwrap().into_raw()
}

#[cfg_attr(not(test), no_mangle)]
pub unsafe extern "C" fn openless_ime_free_string(value: *mut c_char) {
    if !value.is_null() {
        drop(CString::from_raw(value));
    }
}

#[cfg_attr(not(test), no_mangle)]
pub extern "C" fn openless_ime_last_error_code() -> u32 {
    0
}
