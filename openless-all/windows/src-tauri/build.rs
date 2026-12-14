#[path = "../../app/hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    build_namespace::emit("com.openless.app", true);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        link_windows_common_controls_v6_manifest_dependency();
    }
    println!("cargo:rerun-if-changed=src/activity_app_icon_windows.c");
    cc::Build::new()
        .file("src/activity_app_icon_windows.c")
        .compile("openless_activity_app_icon");
    for library in ["windowscodecs", "ole32", "shell32", "user32", "uuid"] {
        println!("cargo:rustc-link-lib={library}");
    }
    println!("cargo::rustc-check-cfg=cfg(local_asr_sherpa)");
    println!("cargo:rustc-cfg=local_asr_sherpa");
    // Materialize embedded assets before rustc timestamps its input files.
    let config = tauri_build::Attributes::new().codegen(tauri_build::CodegenContext::new());
    tauri_build::try_build(config).expect("generate Windows Tauri context");
}

fn link_windows_common_controls_v6_manifest_dependency() {
    let mut source_path = std::path::PathBuf::from(
        std::env::var_os("OUT_DIR").expect("OUT_DIR must be set by Cargo"),
    );
    source_path.push("common-controls-v6-manifest-dependency.c");
    std::fs::write(
        &source_path,
        r#"#pragma comment(linker, "/manifestdependency:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\"")
int openless_common_controls_v6_manifest_dependency_anchor = 0;
"#,
    )
    .expect("write common controls manifest dependency source");
    cc::Build::new()
        .file(&source_path)
        .compile("openless_common_controls_v6_manifest_dependency");
    println!(
        "cargo:rustc-link-arg-bin=openless=/INCLUDE:openless_common_controls_v6_manifest_dependency_anchor"
    );
}
