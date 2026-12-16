use std::path::PathBuf;

#[path = "../../app/hosts/build_namespace.rs"]
mod build_namespace;

fn main() {
    build_namespace::emit("top.openless.linux", true);
    println!("cargo:rerun-if-changed=../../app/package.json");
    println!("cargo:rerun-if-changed=package-revision");
    println!("cargo:rerun-if-env-changed=OPENLESS_LINUX_VERSION");
    let base = read_package_version().expect("package.json must declare the product version");
    let revision = std::fs::read_to_string(
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("package-revision"),
    )
    .expect("Linux package revision is required");
    let revision = revision.trim();
    assert!(
        !revision.is_empty() && revision.bytes().all(|c| c.is_ascii_digit()),
        "invalid Linux package revision"
    );
    let expected = format!("{}-{revision}", base.split('+').next().unwrap_or(&base));
    if let Ok(version) = std::env::var("OPENLESS_LINUX_VERSION") {
        assert_eq!(version, expected, "binary and package versions must match");
    }
    println!("cargo:rustc-env=OPENLESS_APP_VERSION={expected}");
}

fn read_package_version() -> Option<String> {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").ok()?);
    let raw = std::fs::read_to_string(manifest.join("../../app/package.json")).ok()?;
    let key = "\"version\"";
    let rest = &raw[raw.find(key)? + key.len()..];
    let rest = &rest[rest.find(':')? + 1..];
    let rest = &rest[rest.find('"')? + 1..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}
