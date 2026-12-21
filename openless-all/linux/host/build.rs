#[path = "../../app/hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    build_namespace::emit("top.openless.linux", true);
    println!("cargo:rerun-if-env-changed=OPENLESS_LINUX_VERSION");
    let state: serde_json::Value = serde_json::from_str(include_str!("../../../version.json"))
        .expect("invalid version.json");
    let base = state["version"]
        .as_str()
        .filter(|s| !s.is_empty())
        .expect("missing product version");
    let revision = state["revision"]
        .as_u64()
        .filter(|n| *n > 0)
        .expect("invalid Linux package revision");
    let expected = format!("{}-{revision}", base.split('+').next().unwrap_or(base));
    if let Ok(version) = std::env::var("OPENLESS_LINUX_VERSION") {
        assert_eq!(version, expected, "binary and package versions must match");
    }
    println!("cargo:rustc-env=OPENLESS_APP_VERSION={expected}");
}
