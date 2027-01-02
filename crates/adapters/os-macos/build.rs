fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for framework in [
            "AppKit",
            "Carbon",
            "CoreAudio",
            "ImageIO",
            "CoreGraphics",
            "ApplicationServices",
            "ServiceManagement",
            "Security",
            "AVFoundation",
            "UserNotifications",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        let mut build = cc::Build::new();
        build
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-mmacosx-version-min=14.0");
        for file in [
            "src/system.m",
            "src/desktop.m",
            "src/displays.m",
            "src/materials.m",
            "src/updates.m",
            "src/editor.m",
            "src/input.m",
            "src/shell.m",
            "src/history_preview.m",
        ] {
            println!("cargo:rerun-if-changed={file}");
            build.file(file);
        }
        build.compile("openless_macos");
    }
}
