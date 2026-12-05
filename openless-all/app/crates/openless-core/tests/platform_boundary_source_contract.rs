//! Guard the specific boundaries extracted in stage two. This is not a claim
//! that every remaining platform-related DTO or policy has been extracted.
#[test]
fn production_filesystem_contract_cannot_expose_native_objects() {
    for source in [
        include_str!("../src/ports.rs"),
        include_str!("../src/fs_ops.rs"),
        include_str!("../src/filesystem.rs"),
    ] {
        assert!(
            !source.contains("std::fs"),
            "native filesystem type crossed the Host boundary"
        );
        assert!(
            !source.contains("std::os"),
            "native descriptor crossed the Host boundary"
        );
    }
    assert!(!include_str!("../src/cloud_sync_e2ee/local.rs").contains("raw_os_error"));
    assert!(!include_str!("../src/model_store.rs").contains("entry.unpack("));
}
#[test]
fn active_native_matching_and_settings_rules_belong_to_hosts() {
    let scene = include_str!("../src/input_scene.rs");
    assert!(!scene.contains("com.apple."));
    assert!(!scene.contains("strip_prefix(\"windows:"));
    let catalog = include_str!("../src/app_catalog.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    assert!(!catalog.contains("strip_prefix(\"linux:"));
    assert!(!catalog.contains("eq_ignore_ascii_case"));
    let settings = include_str!("../src/settings.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    assert!(!settings.contains("TERMINAL_BUNDLE_PREFIXES"));
    assert!(!settings.contains("WindowsInsertionMode::SendInput"));
    let fixture = include_str!("macos_asr_retirement.rs");
    assert!(!fixture.contains("#[cfg(unix)]"));
    assert!(!fixture.contains("std::os::"));
}
