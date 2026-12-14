#[path = "../../../../hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => macos(),
        Ok("windows") => windows(),
        _ => return,
    }
    if std::env::var_os("OPENLESS_BUNDLE_ID").is_none()
        && std::env::var_os("OPENLESS_APP_DIR_NAME").is_none()
    {
        println!("cargo:rerun-if-env-changed=OPENLESS_BUNDLE_ID");
        println!("cargo:rerun-if-env-changed=OPENLESS_APP_DIR_NAME");
        println!("cargo:rustc-env=OPENLESS_BUILD_BUNDLE_ID=com.openless.app.gpui.dev");
        println!("cargo:rustc-env=OPENLESS_BUILD_DIRECTORY=OpenLess GPUI Dev");
        println!("cargo:rustc-env=OPENLESS_BUILD_LEGACY_DIR=.OpenLess GPUI Dev.com.openless.app.gpui.dev");
    } else {
        build_namespace::emit("com.openless.app", true);
    }
}

fn windows() {
    println!("cargo:rerun-if-changed=windows/panel.c");
    cc::Build::new()
        .file("windows/panel.c")
        .compile("openless_gpui_panel");
    println!(
        "cargo:rerun-if-changed=../../../../../windows/src-tauri/src/activity_app_icon_windows.c"
    );
    cc::Build::new()
        .file("../../../../../windows/src-tauri/src/activity_app_icon_windows.c")
        .compile("openless_activity_app_icon");
    for library in ["windowscodecs", "ole32", "shell32", "shcore", "user32", "uuid"] {
        println!("cargo:rustc-link-lib={library}");
    }
    println!("cargo::rustc-check-cfg=cfg(local_asr_sherpa)");
    println!("cargo:rustc-cfg=local_asr_sherpa");
}

fn macos() {
    println!("cargo:rerun-if-changed=macos/panel.m");
    cc::Build::new()
        .file("macos/panel.m")
        .flag("-fobjc-arc")
        .compile("openless_gpui_panel");
    println!("cargo:rustc-link-lib=framework=ServiceManagement");
    println!("cargo:rustc-link-lib=framework=Speech");
    link_macos_compiler_runtime();
    println!(
        "cargo:rerun-if-changed=../../../../../macos/src-tauri/src/playback_reference_macos.m"
    );
    cc::Build::new()
        .file("../../../../../macos/src-tauri/src/playback_reference_macos.m")
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=14.0")
        .compile("openless_playback_reference");
    println!("cargo:rerun-if-changed=../../../../../macos/src-tauri/src/macos_mic_mode.m");
    cc::Build::new()
        .file("../../../../../macos/src-tauri/src/macos_mic_mode.m")
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=14.0")
        .compile("openless_macos_mic_mode");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=ApplicationServices");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_arch == "aarch64" {
        build_experimental_gemma();
    }
}

fn build_experimental_gemma() {
    const SOURCE: &str = "../../../../../macos/src-tauri/src/asr/local/experimental/gemma.swift";
    println!("cargo:rerun-if-changed={SOURCE}");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let status = std::process::Command::new("xcrun")
        .args([
            "swiftc",
            "-O",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-module-name",
            "OpenlessGemma",
            "-target",
            "arm64-apple-macosx14.0",
            SOURCE,
            "-o",
        ])
        .arg(out.join("libOpenlessGemma.a"))
        .status()
        .expect("Swift compiler is required for the experimental Core ML adapter");
    assert!(
        status.success(),
        "experimental Core ML adapter failed to compile"
    );
    let swift = std::process::Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .expect("find swiftc");
    let compiler = std::path::PathBuf::from(String::from_utf8(swift.stdout).unwrap().trim());
    let libraries = compiler
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", libraries.display());
    println!("cargo:rustc-link-lib=static=OpenlessGemma");
    println!("cargo:rustc-link-lib=framework=CoreML");
    println!("cargo:rustc-link-lib=framework=Accelerate");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

/// Native Apple adapters use availability checks. Rust links with
/// `-nodefaultlibs`, so the availability helper from Apple compiler-rt must be
/// added explicitly or Apple Silicon release links fail on macOS 14 targets.
fn link_macos_compiler_runtime() {
    let compiler = cc::Build::new().get_compiler();
    let output = std::process::Command::new(compiler.path())
        .arg("-print-resource-dir")
        .output()
        .expect("failed to query the macOS compiler resource directory");
    if !output.status.success() {
        panic!(
            "macOS compiler did not return its resource directory (status {})",
            output.status
        );
    }

    let resource_dir = String::from_utf8(output.stdout)
        .expect("macOS compiler resource directory was not UTF-8")
        .trim()
        .to_owned();
    let runtime_dir = std::path::PathBuf::from(resource_dir)
        .join("lib")
        .join("darwin");
    if !runtime_dir.join("libclang_rt.osx.a").exists() {
        panic!(
            "macOS compiler runtime not found at {}",
            runtime_dir.display()
        );
    }

    println!("cargo:rustc-link-search=native={}", runtime_dir.display());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
