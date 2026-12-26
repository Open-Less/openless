fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let sources = ["src/microphone_mode.m", "src/accessibility.m"];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=ApplicationServices");
    println!("cargo:rustc-link-lib=framework=Foundation");
    cc::Build::new()
        .files(sources)
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=14.0")
        .compile("openless_macos_permissions");
}
