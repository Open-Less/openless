fn main() {
    println!("cargo:rerun-if-changed=Info.plist");
    let plist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Info.plist");
    // LaunchServices needs the helper's agent identity before AppKit starts.
    println!(
        "cargo:rustc-link-arg-bin=openless-native-capsule=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
}
