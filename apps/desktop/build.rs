use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    openless_build_support::emit_desktop_identity("com.openless.app");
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
            link_macos_compiler_runtime(compiler.path());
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
                build_swift_adapters();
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

fn build_swift_adapters() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let swift = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .expect("find swiftc");
    assert!(
        swift.status.success(),
        "Swift compiler is required for the native macOS adapters"
    );
    let compiler = PathBuf::from(String::from_utf8(swift.stdout).unwrap().trim());
    let libraries = compiler
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", libraries.display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    for (module, filename) in [
        ("OpenlessGemma", "local/experimental/gemma.swift"),
        ("OpenlessSpeechAnalyzer", "apple_speech_analyzer.swift"),
    ] {
        let source = format!("../../platforms/macos/host/src/asr/{filename}");
        println!("cargo:rerun-if-changed={source}");
        let status = Command::new("xcrun")
            .args([
                "swiftc",
                "-O",
                "-parse-as-library",
                "-emit-library",
                "-static",
                "-module-name",
                module,
                "-target",
                "arm64-apple-macosx14.0",
                &source,
                "-o",
            ])
            .arg(out.join(format!("lib{module}.a")))
            .status()
            .expect("run Swift compiler");
        assert!(status.success(), "Swift module {module} failed to compile");
        println!("cargo:rustc-link-lib=static={module}");
    }
    println!("cargo:rustc-link-lib=framework=CoreML");
    println!("cargo:rustc-link-lib=framework=Accelerate");
}

/// Native Apple adapters use availability checks. Rust links with
/// `-nodefaultlibs`, so the availability helper from Apple compiler-rt must be
/// added explicitly or Apple Silicon release links fail on macOS 14 targets.
fn link_macos_compiler_runtime(compiler: &Path) {
    let output = Command::new(compiler)
        .arg("-print-resource-dir")
        .output()
        .expect("failed to query the macOS compiler resource directory");
    assert!(
        output.status.success(),
        "macOS compiler did not return its resource directory (status {})",
        output.status
    );

    let resource_dir = String::from_utf8(output.stdout)
        .expect("macOS compiler resource directory was not UTF-8")
        .trim()
        .to_owned();
    let runtime_dir = PathBuf::from(resource_dir).join("lib").join("darwin");
    assert!(
        runtime_dir.join("libclang_rt.osx.a").exists(),
        "macOS compiler runtime not found at {}",
        runtime_dir.display()
    );

    println!("cargo:rustc-link-search=native={}", runtime_dir.display());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
