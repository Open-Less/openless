//! Report compiled host readiness without initializing a backend or accessing user data.
fn main() {
    // The exported pointer refers to static, NUL-terminated host metadata.
    let metadata =
        unsafe { std::ffi::CStr::from_ptr(openless_lib::openless_android_host_metadata()) };
    let json = metadata
        .to_str()
        .expect("host metadata is UTF-8")
        .strip_prefix("OPENLESS_ANDROID_HOST_META_V1:")
        .expect("host metadata has the versioned prefix");
    println!("{json}");
}
