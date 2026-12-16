#[path = "../hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    build_namespace::emit("com.openless.app", false);
    println!("cargo:rustc-link-lib=c++_static");
    println!("cargo:rustc-link-lib=c++abi");
    println!("cargo::rustc-check-cfg=cfg(local_asr_sherpa)");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
        println!("cargo:rustc-cfg=local_asr_sherpa");
    }
    tauri_build::build();
}
