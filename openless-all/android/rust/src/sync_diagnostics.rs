//! Deliberately narrow logcat bridge: only value-free restore/capture diagnostics opt in.
#[cfg(target_os = "android")]
struct RestoreLogger;
#[cfg(target_os = "android")]
impl log::Log for RestoreLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        matches!(metadata.target(), "openless_sync_restore" | "openless_capture")
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) { return; }
        let Ok(message) = std::ffi::CString::new(record.args().to_string()) else { return; };
        #[link(name = "log")]
        extern "C" { fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32; }
        let tag = if record.target() == "openless_capture" { c"OpenLessCapture" } else { c"OpenLessSyncRestore" };
        unsafe { __android_log_write(5, tag.as_ptr(), message.as_ptr()); }
    }
    fn flush(&self) {}
}
pub fn install() {
    #[cfg(target_os = "android")]
    {
        static LOGGER: RestoreLogger = RestoreLogger;
        if log::set_logger(&LOGGER).is_ok() { log::set_max_level(log::LevelFilter::Info); }
    }
}
