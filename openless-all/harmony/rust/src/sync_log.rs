//! Only value-free Core restore diagnostics reach hilog. Never forward general
//! Rust logs: other targets may contain account/server or credential details.
#[cfg(target_env = "ohos")]
mod platform {
    struct SyncLog;
    static LOGGER: SyncLog = SyncLog;
    #[link(name = "hilog_ndk.z")]
    extern "C" {
        fn OH_LOG_Print(
            kind: u32,
            level: u32,
            domain: u32,
            tag: *const std::ffi::c_char,
            format: *const std::ffi::c_char,
            ...
        ) -> i32;
    }
    impl log::Log for SyncLog {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.target() == "openless_sync_restore"
        }
        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            if let Ok(message) = std::ffi::CString::new(record.args().to_string()) {
                unsafe {
                    OH_LOG_Print(
                        0,
                        5,
                        0,
                        c"OpenLessSync".as_ptr(),
                        c"%{public}s".as_ptr(),
                        message.as_ptr(),
                    );
                }
            }
        }
        fn flush(&self) {}
    }
    pub(super) fn initialize() {
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
    }
}
pub(super) fn initialize() {
    #[cfg(target_env = "ohos")]
    platform::initialize();
}
