use openless_build_support::{build_namespace, speech_build};

fn main() {
    build_namespace::emit("com.openless.app", true);
    println!("cargo:rerun-if-changed=updater.pub");
    println!(
        "cargo:rustc-env=OPENLESS_UPDATER_PUBKEY={}",
        include_str!("updater.pub").trim()
    );
    println!("cargo::rustc-check-cfg=cfg(local_asr_sherpa)");
    match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => {
            println!("cargo:rerun-if-changed=../../platforms/macos/src/accessibility_grants.h");
            let compiler = cc::Build::new().get_compiler();
            speech_build::link_macos_compiler_runtime(compiler.path());
            if std::env::var("PROFILE").as_deref() == Ok("release")
                && std::env::var("DEBUG").as_deref() == Ok("false")
            {
                // Drop local linker symbols from the packaged executable only.
                println!("cargo:rustc-link-arg-bin=openless=-Wl,-x");
            }
            for library in [
                "Speech",
                "AVFoundation",
                "AppKit",
                "ApplicationServices",
                "Foundation",
                "CoreAudio",
                "CoreGraphics",
            ] {
                println!("cargo:rustc-link-lib=framework={library}");
            }
            for unit in [
                "playback_reference_macos",
                "activity_app_icon_macos",
                "smart_mic_session",
                "accessibility_guide_macos",
            ] {
                let source = format!("../../platforms/macos/host/src/{unit}.m");
                println!("cargo:rerun-if-changed={source}");
                cc::Build::new()
                    .file(source)
                    .flag("-fobjc-arc")
                    .flag("-mmacosx-version-min=14.0")
                    .compile(unit);
            }
            if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
                speech_build::build_experimental_gemma(
                    "../../platforms/macos/host/src/asr/local/experimental/gemma.swift",
                );
                speech_build::build_swift(
                    "OpenlessSpeechAnalyzer",
                    "../../platforms/macos/host/src/asr/apple_speech_analyzer.swift",
                );
            }
        }
        "windows" => {
            #[cfg(windows)]
            {
                println!("cargo:rerun-if-changed=app.rc");
                println!("cargo:rerun-if-changed=../../shared/assets/desktop/icon.ico");
                let flags = [
                    concat!("OL_MAJOR=", env!("CARGO_PKG_VERSION_MAJOR")),
                    concat!("OL_MINOR=", env!("CARGO_PKG_VERSION_MINOR")),
                    concat!("OL_PATCH=", env!("CARGO_PKG_VERSION_PATCH")),
                    concat!("OL_VERSION=\"", env!("CARGO_PKG_VERSION"), "\""),
                ];
                embed_resource::compile_for("app.rc", ["openless"], &flags)
                    .manifest_required()
                    .expect("Windows icon and version resources");
            }
            println!("cargo:rustc-cfg=local_asr_sherpa");
            let source = "../../platforms/windows/host/src/activity_app_icon_windows.c";
            println!("cargo:rerun-if-changed={source}");
            cc::Build::new()
                .file(source)
                .compile("openless_activity_app_icon");
            for library in ["windowscodecs", "ole32", "shell32", "user32", "uuid"] {
                println!("cargo:rustc-link-lib={library}");
            }
        }
        _ => panic!("Use apps/desktop/linux/Cargo.toml for the Linux audio backend"),
    }
}
