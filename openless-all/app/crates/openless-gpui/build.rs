use std::process::Command;

fn main() {
    let root = std::path::Path::new(file!()).parent().unwrap();
    println!(
        "cargo:rerun-if-changed={}",
        root.join("../../src/i18n").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("catalogs.mjs").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("../../src/ui/icons/Icon.tsx").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("../../package-lock.json").display()
    );
    let status = Command::new("node")
        .args(["--import", "tsx"])
        .arg(root.join("catalogs.mjs"))
        .status()
        .expect("Node.js 24 is required to read the shared translation sources");
    assert!(status.success(), "could not extract OpenLess translations");
}
