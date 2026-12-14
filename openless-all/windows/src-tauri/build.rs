#[path = "../../app/hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    build_namespace::emit("com.openless.app", true);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Wry imports TaskDialogIndirect; test executables need Common Controls v6 too.
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
    println!("cargo:rerun-if-changed=../native/activity_app_icon_windows.c");
    cc::Build::new()
        .file("../native/activity_app_icon_windows.c")
        .compile("openless_activity_app_icon");
    for library in ["windowscodecs", "ole32", "shell32", "user32", "uuid"] {
        println!("cargo:rustc-link-lib={library}");
    }
    println!("cargo::rustc-check-cfg=cfg(local_asr_sherpa)");
    println!("cargo:rustc-cfg=local_asr_sherpa");
    tauri_build::build();
}
