fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/accessibility.m");
        println!("cargo:rerun-if-changed=src/titlebar.m");
        println!("cargo:rustc-link-lib=framework=AppKit");
        cc::Build::new()
            .flag("-fobjc-arc")
            .file("src/accessibility.m")
            .file("src/titlebar.m")
            .compile("openless_accessibility");
    }
}
