//! Guard platform, filesystem, and policy isolation boundaries across all of
//! `openless-core`. Replaces prose-only rules in `docs/development/` with
//! executable CI assertions.

use std::path::{Path, PathBuf};

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("read source directory")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn has_direct_std_fs(source: &str) -> bool {
    let compact: String = source.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.contains("std::fs") {
        return true;
    }
    // Grouped imports can put the filesystem module after other (possibly
    // nested) imports. Inspect the entire balanced group, including aliases.
    for (offset, items) in compact.match_indices("std::{") {
        let start = items.len();
        let mut depth = 1;
        let group = &compact[offset + start..];
        let end = group
            .char_indices()
            .find_map(|(index, ch)| {
                match ch {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(index)
            })
            .unwrap_or(group.len());
        if group[..end]
            .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
            .any(|item| item == "fs" || item.starts_with("fsas"))
        {
            return true;
        }
    }
    false
}

#[test]
fn direct_filesystem_detection_covers_operations_and_import_aliases() {
    for source in [
        "std::fs::metadata(path)",
        "std::fs::read_dir(path)",
        "std::fs::rename(from, to)",
        "std :: fs :: read(path)",
        "use std::fs as fs; fs::metadata(path);",
        "// import follows a comment\nuse std::{fs};",
        "fn example() { use std::{io::{self, Read}, fs as native}; }",
        "use std::{fs::{metadata, rename}};",
        "pub use ::std::{io, fs};",
    ] {
        assert!(
            has_direct_std_fs(source),
            "missed filesystem access: {source}"
        );
    }
    for source in ["use std::io;", "use std::{io::{self, Read}, path::Path};"] {
        assert!(
            !has_direct_std_fs(source),
            "unexpected filesystem access: {source}"
        );
    }
}

fn is_test_only_src_file(rel: &str) -> bool {
    rel.ends_with("_tests.rs")
        || rel.ends_with("/tests.rs")
        || rel == "tests.rs"
        || rel.contains("/tests/")
        || rel.starts_with("tests/")
}

fn production_source_prefix(source: &str) -> &str {
    // Strip trailing `#[cfg(test)] mod ...` blocks so unit tests inside a source
    // file can stay adjacent without weakening production-code scanning.
    let mut offset = 0;
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        if line.trim() == "#[cfg(test)]" {
            let next_non_empty = lines[idx + 1..]
                .iter()
                .map(|l| l.trim())
                .find(|l| !l.is_empty());
            if next_non_empty.is_some_and(|next| {
                next.starts_with("mod ")
                    || next.starts_with("pub mod ")
                    || next.starts_with("pub(crate) mod ")
            }) {
                return &source[..offset];
            }
        }
        offset += line.len();
    }
    source
}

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
fn all_core_production_sources_forbid_platform_selectors_and_direct_fs() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_root = crate_root.join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_root, &mut files);
    assert!(!files.is_empty(), "expected openless-core source files");

    let forbidden = [
        (
            "target_os",
            "compile-time target_os selector belongs in a Host",
        ),
        (
            "target_env",
            "compile-time target_env selector belongs in a Host",
        ),
        (
            "target_arch",
            "compile-time target_arch selector belongs in a Host",
        ),
        (
            "cfg(unix)",
            "compile-time cfg(unix) selector belongs in a Host",
        ),
        (
            "cfg(windows)",
            "compile-time cfg(windows) selector belongs in a Host",
        ),
        (
            "std::os::",
            "OS-specific std::os APIs belong in a Host adapter",
        ),
        (
            "current_host_transitional",
            "retired transitional host profile must not return",
        ),
        (
            "is_retired_macos_asr_provider",
            "macOS retired ASR list belongs in Host policy",
        ),
        (
            "retire_macos_local_models",
            "use generic retire_generic_local_models with Host list",
        ),
    ];

    for file in files {
        let rel = file
            .strip_prefix(&src_root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if is_test_only_src_file(&rel) {
            continue;
        }
        let raw = std::fs::read_to_string(&file).expect("read core source");
        let prod = production_source_prefix(&raw);
        for (needle, reason) in forbidden {
            assert!(
                !prod.contains(needle),
                "openless-core/src/{rel} contains forbidden `{needle}`: {reason}"
            );
        }

        // `ime_resources` retains one Host-validated, read-only file handle solely
        // for the existing mmap owner. Core must not open, read, rename, or import
        // the filesystem module directly. Any other std::fs reference is forbidden.
        let filesystem_source = if rel == "ime_resources.rs" {
            prod.replacen("file: &std::fs::File,", "file: &FileHandle,", 1)
        } else {
            prod.to_owned()
        };
        assert!(
            !has_direct_std_fs(&filesystem_source),
            "openless-core/src/{rel} contains direct std::fs access or import"
        );
    }
}

#[test]
fn core_integration_tests_forbid_compile_target_selectors() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tests_root = crate_root.join("tests");
    let mut files = Vec::new();
    collect_rs_files(&tests_root, &mut files);
    assert!(
        !files.is_empty(),
        "expected openless-core integration tests"
    );

    let forbidden = ["target_os", "target_env", "target_arch"];
    for file in files {
        let rel = file
            .strip_prefix(&tests_root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if rel == "platform_boundary_source_contract.rs" {
            continue;
        }
        let raw = std::fs::read_to_string(&file).expect("read core integration test");
        for needle in forbidden {
            assert!(
                !raw.contains(needle),
                "openless-core/tests/{rel} must remain target-agnostic (found `{needle}`)"
            );
        }
    }
}

#[test]
fn platform_profile_core_module_exposes_no_named_host_factories() {
    let profile_prod = production_source_prefix(include_str!("../src/platform_profile.rs"));
    for host in ["macos", "windows", "linux", "android", "ios", "harmony"] {
        let signature = format!("pub fn {host}(");
        assert!(
            !profile_prod.contains(&signature),
            "platform_profile.rs must not re-add named host factory `{signature}`"
        );
    }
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
