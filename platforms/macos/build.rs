fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let source = "src/microphone_mode.m";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=Foundation");
    cc::Build::new()
        .file(source)
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=14.0")
        .compile("openless_microphone_mode");
}
