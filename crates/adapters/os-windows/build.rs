fn main() {
    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        for library in [
            "shell32", "user32", "gdi32", "ole32", "advapi32", "wintrust", "uuid", "shlwapi",
            "version",
        ] {
            println!("cargo:rustc-link-lib={library}");
        }
        let mut cc = cc::Build::new();
        cc.cpp(true)
            .flag_if_supported("/EHsc")
            .define("UNICODE", None)
            .define("_UNICODE", None)
            .define("NOMINMAX", None)
            .define("_WIN32_WINNT", "0x0A00")
            .std("c++17");
        for source in ["src/system.cpp", "src/editor.cpp"] {
            println!("cargo:rerun-if-changed={source}");
            cc.file(source);
        }
        cc.compile("openless_win32");
    }
}
