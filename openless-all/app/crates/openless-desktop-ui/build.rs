use std::process::Command;

fn main() {
    for path in [
        "src",
        "../openless-desktop-bridge/src",
        "../../src/i18n",
        "../../src/features/settings/shell/navigation.ts",
        "../../src/lib/appVersion.ts",
        "../../package.json",
        "translations.mjs",
        "resolve.mjs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let status = Command::new("node")
        .args(["--experimental-strip-types", "translations.mjs"])
        .status()
        .expect("Node.js 22.6+ is required for desktop translations");
    assert!(status.success(), "could not load desktop translations");
}
