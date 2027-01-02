//! Main-thread native resources and local calendar boundaries.
use crate::{SystemClock, system::take};
use openless_lifecycle_contract::Clock;
use openless_values::{BoxFuture, MonotonicTick, WallTimestamp};
use std::{
    collections::HashMap,
    ffi::{CString, c_char, c_void},
    path::PathBuf,
};

unsafe extern "C" {
    fn ol_ordinal(ms: i64) -> i32;
    fn ol_days(ms: i64, output: *mut i64, count: usize);
    fn ol_year(ms: i64, start: *mut i64, weekday: *mut i32, count: *mut i32);
    fn ol_format(ms: i64, locale: *const c_char, format: *const c_char) -> *mut c_char;
    fn ol_decimal(value: f64, locale: *const c_char) -> *mut c_char;
    fn ol_language() -> *mut c_char;
    fn ol_reduced_motion() -> bool;
    fn ol_dark() -> bool;
    fn ol_picker(kind: i32, suggested: *const c_char) -> *mut c_char;
    fn ol_tutorial(name: *const c_char, ms: u64) -> bool;
    fn ol_cue();
    fn ol_applications() -> *mut c_char;
    fn ol_application_icon(bundle: *const c_char, length: *mut usize) -> *mut u8;
    fn free(bytes: *mut c_void);
}
pub struct DeviceClock;
impl Clock for DeviceClock {
    fn monotonic(&self) -> MonotonicTick {
        SystemClock.monotonic()
    }
    fn wall_time(&self) -> WallTimestamp {
        SystemClock.wall_time()
    }
    fn local_day(&self) -> i32 {
        unsafe { ol_ordinal(self.wall_time().0) }
    }
    fn sleep_until(&self, deadline: MonotonicTick) -> BoxFuture<'_, ()> {
        SystemClock.sleep_until(deadline)
    }
}
pub fn days(now: WallTimestamp, count: usize) -> Vec<i64> {
    let mut days = vec![0; count + 1];
    unsafe { ol_days(now.0, days.as_mut_ptr(), days.len()) }
    days
}
pub fn year(now: WallTimestamp) -> (i64, usize, usize) {
    let (mut start, mut weekday, mut count) = (0, 0, 0);
    unsafe { ol_year(now.0, &mut start, &mut weekday, &mut count) }
    (start, weekday as usize, count as usize)
}
pub fn timestamp(now: WallTimestamp, locale: &str, format: &str) -> String {
    let locale = CString::new(locale).unwrap_or_default();
    let format = CString::new(format).unwrap_or_default();
    take(unsafe { ol_format(now.0, locale.as_ptr(), format.as_ptr()) }).unwrap_or_default()
}
pub fn decimal(value: f64, locale: &str) -> String {
    let locale = CString::new(locale).unwrap_or_default();
    take(unsafe { ol_decimal(value, locale.as_ptr()) }).unwrap_or_default()
}
pub fn language() -> String {
    take(unsafe { ol_language() }).unwrap_or_else(|| "en".into())
}
pub fn reduce_motion() -> bool {
    unsafe { ol_reduced_motion() }
}
pub fn dark() -> bool {
    unsafe { ol_dark() }
}
pub fn pick(directory: bool) -> Option<PathBuf> {
    take(unsafe { ol_picker(directory.into(), std::ptr::null()) }).map(PathBuf::from)
}
pub fn save_as(name: &str) -> Option<PathBuf> {
    let name = CString::new(name).ok()?;
    take(unsafe { ol_picker(2, name.as_ptr()) }).map(PathBuf::from)
}
pub fn tutorial(lesson: Option<&str>, ms: u64) -> bool {
    let name = lesson.and_then(|s| CString::new(s).ok());
    unsafe { ol_tutorial(name.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()), ms) }
}
pub fn cue() {
    unsafe { ol_cue() }
}
pub fn applications() -> HashMap<String, String> {
    take(unsafe { ol_applications() })
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub fn application_icon(bundle: &str) -> Option<Vec<u8>> {
    let bundle = CString::new(bundle).ok()?;
    let mut size = 0;
    // AppKit returns a malloc-owned 64pt PNG detached from the application bundle.
    unsafe {
        let data = ol_application_icon(bundle.as_ptr(), &mut size);
        if data.is_null() {
            return None;
        }
        let png = std::slice::from_raw_parts(data, size).to_vec();
        free(data.cast());
        Some(png)
    }
}
