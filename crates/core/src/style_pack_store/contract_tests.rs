use crate::fs_ops as fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use std::sync::Mutex;
use uuid::Uuid;
use zip::write::SimpleFileOptions;

use super::{migrate_style_packs_from_preferences, sync_style_pack_preferences, StylePackStore};
use crate::shared_types::UserPreferences;
use crate::store::{DocHandle, Scope};
use crate::style_pack_archive::{
    MAX_ENTRY_UNCOMPRESSED_BYTES, MAX_EXAMPLES_BYTES, MAX_ICON_BYTES, MAX_MANIFEST_BYTES,
    MAX_PROMPT_BYTES, MAX_TOTAL_UNCOMPRESSED_BYTES, STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES,
};
use crate::style_packs::releases;
use crate::style_packs::{
    builtin_style_packs, CustomStylePrompts, StylePack, StylePackExample, StyleSystemPrompts,
};
use crate::types::PolishMode;

const VALID_PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "openless-style-pack-{label}-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&path).expect("create test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_store(root: &Path, packs: Vec<StylePack>) -> StylePackStore {
    let asset_root = root.join("assets");
    fs::create_dir_all(&asset_root).expect("create asset root");
    let doc = DocHandle::open(
        &Scope::file(root.join("style-packs.json")),
        "style-packs.json",
    );
    doc.store(|tx| crate::store::style_pack_rows::replace_all(tx, &packs))
        .expect("persist fixture packs");
    StylePackStore {
        doc: Some(doc),
        asset_root: Some(asset_root),
        state: Mutex::new(packs),
    }
}

fn manifest(prompt_file: &str, examples_file: &str, icon_file: Option<&str>) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "schemaVersion": 1,
        "id": "test-pack",
        "name": "Test Pack",
        "description": "security fixture",
        "author": "OpenLess",
        "version": "1.0.0",
        "baseMode": "light",
        "tags": ["test"],
        "promptFile": prompt_file,
        "examplesFile": examples_file,
        "iconFile": icon_file,
    }))
    .expect("encode manifest")
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = fs::create_file(path).expect("create zip");
    let mut writer = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, contents) in entries {
        writer.start_file(*name, options).expect("start zip entry");
        writer.write_all(contents).expect("write zip entry");
    }
    writer.finish().expect("finish zip");
}

fn duplicate_central_directory_entry(path: &Path, entry_name: &str, extra_copies: usize) {
    const CENTRAL_HEADER: &[u8; 4] = b"PK\x01\x02";
    const EOCD: &[u8; 4] = b"PK\x05\x06";
    const CENTRAL_HEADER_LEN: usize = 46;

    let mut bytes = fs::read(path).expect("read zip fixture");
    let eocd_offset = bytes
        .windows(EOCD.len())
        .rposition(|window| window == EOCD)
        .expect("find zip EOCD");
    let original_count = u16::from_le_bytes(
        bytes[eocd_offset + 10..eocd_offset + 12]
            .try_into()
            .expect("EOCD entry count"),
    );
    let original_central_size = u32::from_le_bytes(
        bytes[eocd_offset + 12..eocd_offset + 16]
            .try_into()
            .expect("EOCD central size"),
    );
    let mut offset = u32::from_le_bytes(
        bytes[eocd_offset + 16..eocd_offset + 20]
            .try_into()
            .expect("EOCD central offset"),
    ) as usize;

    let mut selected_record = None;
    for _ in 0..original_count {
        assert_eq!(
            bytes.get(offset..offset + CENTRAL_HEADER.len()),
            Some(CENTRAL_HEADER.as_slice()),
            "central directory signature"
        );
        let name_len = u16::from_le_bytes(
            bytes[offset + 28..offset + 30]
                .try_into()
                .expect("central name length"),
        ) as usize;
        let extra_len = u16::from_le_bytes(
            bytes[offset + 30..offset + 32]
                .try_into()
                .expect("central extra length"),
        ) as usize;
        let comment_len = u16::from_le_bytes(
            bytes[offset + 32..offset + 34]
                .try_into()
                .expect("central comment length"),
        ) as usize;
        let end = offset + CENTRAL_HEADER_LEN + name_len + extra_len + comment_len;
        if &bytes[offset + CENTRAL_HEADER_LEN..offset + CENTRAL_HEADER_LEN + name_len]
            == entry_name.as_bytes()
        {
            selected_record = Some(bytes[offset..end].to_vec());
        }
        offset = end;
    }

    let record = selected_record.expect("selected central directory entry");
    let added = record.repeat(extra_copies);
    bytes.splice(eocd_offset..eocd_offset, added.iter().copied());
    let new_eocd_offset = eocd_offset + added.len();
    let new_count = original_count
        .checked_add(u16::try_from(extra_copies).expect("fixture copy count fits u16"))
        .expect("fixture entry count fits u16");
    bytes[new_eocd_offset + 8..new_eocd_offset + 10].copy_from_slice(&new_count.to_le_bytes());
    bytes[new_eocd_offset + 10..new_eocd_offset + 12].copy_from_slice(&new_count.to_le_bytes());
    let new_central_size = original_central_size
        .checked_add(u32::try_from(added.len()).expect("fixture size fits u32"))
        .expect("fixture central size fits u32");
    bytes[new_eocd_offset + 12..new_eocd_offset + 16]
        .copy_from_slice(&new_central_size.to_le_bytes());
    fs::write(path, bytes).expect("write duplicate central directory fixture");
}

fn valid_archive(path: &Path, icon: Option<&[u8]>) {
    let manifest = manifest(
        "prompt.md",
        "examples.json",
        icon.map(|_| "assets/icon.png"),
    );
    let examples = serde_json::to_vec(&vec![StylePackExample {
        title: Some("Greeting".into()),
        input: "hello".into(),
        output: "Hello!".into(),
    }])
    .expect("encode examples");
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("manifest.json", &manifest),
        ("prompt.md", b"Write clearly and concisely."),
        ("examples.json", &examples),
    ];
    if let Some(icon) = icon {
        entries.push(("assets/icon.png", icon));
    }
    write_zip(path, &entries);
}

fn assert_import_error_contains(store: &StylePackStore, zip_path: &Path, expected: &str) {
    let error = store
        .import_from_zip(zip_path)
        .expect_err("archive must be rejected");
    let message = format!("{error:#}");
    assert!(
        message.contains(expected),
        "expected error containing {expected:?}, got {message:?}"
    );
    assert!(
        store.state.lock().unwrap().is_empty(),
        "rejected import changed state"
    );
}

#[test]
fn import_rejects_duplicate_physical_manifest_entry() {
    let root = TestDir::new("duplicate-manifest");
    let zip_path = root.path().join("duplicate-manifest.zip");
    valid_archive(&zip_path, None);
    duplicate_central_directory_entry(&zip_path, "manifest.json", 1);
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "duplicate physical");
}

#[test]
fn import_rejects_duplicate_physical_manifest_selected_prompt_entry() {
    let root = TestDir::new("duplicate-prompt");
    let zip_path = root.path().join("duplicate-prompt.zip");
    valid_archive(&zip_path, None);
    duplicate_central_directory_entry(&zip_path, "prompt.md", 1);
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "duplicate physical");
}

#[test]
fn import_rejects_duplicate_physical_manifest_selected_icon_entry() {
    let root = TestDir::new("duplicate-icon");
    let zip_path = root.path().join("duplicate-icon.zip");
    valid_archive(&zip_path, Some(VALID_PNG_1X1));
    duplicate_central_directory_entry(&zip_path, "assets/icon.png", 1);
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "duplicate physical");
}

#[test]
fn import_rejects_more_than_sixteen_physical_entries_even_when_names_repeat() {
    let root = TestDir::new("physical-entry-count");
    let zip_path = root.path().join("physical-entry-count.zip");
    valid_archive(&zip_path, None);
    duplicate_central_directory_entry(&zip_path, "prompt.md", 14);
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "physical entries");
}

#[test]
fn import_rejects_compressed_archive_over_limit_before_zip_parsing() {
    let root = TestDir::new("compressed-limit");
    let zip_path = root.path().join("oversized.zip");
    fs::write(
        &zip_path,
        vec![0u8; STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES + 1],
    )
    .expect("write oversized archive");
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "compressed size");
}

#[test]
fn import_rejects_oversized_manifest_independently() {
    let root = TestDir::new("manifest-limit");
    let zip_path = root.path().join("manifest.zip");
    let oversized_manifest = vec![b' '; MAX_MANIFEST_BYTES + 1];
    write_zip(&zip_path, &[("manifest.json", &oversized_manifest)]);
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "manifest.json declared size");
}

#[test]
fn import_rejects_bomb_shaped_prompt_before_unbounded_allocation() {
    let root = TestDir::new("prompt-bomb");
    let zip_path = root.path().join("bomb.zip");
    let manifest = manifest("prompt.md", "examples.json", None);
    let prompt = vec![b'a'; MAX_PROMPT_BYTES + 1];
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", &prompt),
            ("examples.json", b"[]"),
        ],
    );
    assert!(
        fs::metadata(&zip_path).expect("zip metadata").len()
            < STYLE_PACK_ARCHIVE_MAX_COMPRESSED_BYTES as u64,
        "fixture must be highly compressed"
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "prompt.md declared size");
}

#[test]
fn import_rejects_oversized_examples_independently() {
    let root = TestDir::new("examples-limit");
    let zip_path = root.path().join("examples.zip");
    let manifest = manifest("prompt.md", "examples.json", None);
    let examples = vec![b' '; MAX_EXAMPLES_BYTES + 1];
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", b"prompt"),
            ("examples.json", &examples),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "examples.json declared size");
}

#[test]
fn import_rejects_oversized_icon_without_leaving_assets() {
    let root = TestDir::new("icon-limit");
    let zip_path = root.path().join("icon.zip");
    let manifest = manifest("prompt.md", "examples.json", Some("assets/icon.png"));
    let mut icon = VALID_PNG_1X1.to_vec();
    icon.resize(MAX_ICON_BYTES + 1, 0);
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", b"prompt"),
            ("examples.json", b"[]"),
            ("assets/icon.png", &icon),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "assets/icon.png declared size");
    assert!(
        !root.path().join("assets/test-pack").exists(),
        "rejected icon left a partial asset directory"
    );
}

#[test]
fn import_rejects_single_entry_over_generic_limit() {
    let root = TestDir::new("entry-limit");
    let zip_path = root.path().join("entry.zip");
    let manifest = manifest("prompt.md", "examples.json", None);
    let oversized_extra = vec![b'x'; MAX_ENTRY_UNCOMPRESSED_BYTES + 1];
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", b"prompt"),
            ("examples.json", b"[]"),
            ("extra.txt", &oversized_extra),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "extra.txt declared size");
}

#[test]
fn import_rejects_total_declared_uncompressed_size_over_limit() {
    let root = TestDir::new("total-limit");
    let zip_path = root.path().join("total.zip");
    let manifest = manifest("prompt.md", "examples.json", None);
    let large = vec![b'x'; 60 * 1024];
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", &large),
            ("examples.json", &large),
            ("extra-1.txt", &large),
            ("extra-2.txt", &large),
            ("extra-3.txt", &large),
        ],
    );
    assert!(
        5 * large.len() > MAX_TOTAL_UNCOMPRESSED_BYTES,
        "fixture must cross total uncompressed limit"
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "total declared uncompressed size");
}

#[test]
fn import_rejects_unsafe_manifest_selected_path() {
    let root = TestDir::new("unsafe-path");
    let zip_path = root.path().join("unsafe.zip");
    let manifest = manifest("../prompt.md", "examples.json", None);
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("../prompt.md", b"escaped prompt"),
            ("examples.json", b"[]"),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "unsafe");
}

#[test]
fn import_rejects_malformed_backslash_entry_name() {
    let root = TestDir::new("backslash-name");
    let zip_path = root.path().join("backslash.zip");
    let manifest = manifest("folder\\prompt.md", "examples.json", None);
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("folder\\prompt.md", b"prompt"),
            ("examples.json", b"[]"),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "unsafe");
}

#[test]
fn import_rejects_icon_extension_content_mismatch() {
    let root = TestDir::new("icon-mismatch");
    let zip_path = root.path().join("mismatch.zip");
    let manifest = manifest("prompt.md", "examples.json", Some("assets/icon.png"));
    write_zip(
        &zip_path,
        &[
            ("manifest.json", &manifest),
            ("prompt.md", b"prompt"),
            ("examples.json", b"[]"),
            ("assets/icon.png", b"not a png"),
        ],
    );
    let store = test_store(root.path(), Vec::new());

    assert_import_error_contains(&store, &zip_path, "PNG");
    assert!(!root.path().join("assets/test-pack").exists());
}

#[test]
fn import_rolls_back_icon_and_state_when_store_persistence_fails() {
    let root = TestDir::new("rollback");
    let zip_path = root.path().join("valid.zip");
    valid_archive(&zip_path, Some(VALID_PNG_1X1));
    let mut store = test_store(root.path(), Vec::new());
    // A directory where the database file must be makes every write fail.
    let invalid_store_path = root.path().join("blocked-store");
    fs::create_dir_all(invalid_store_path.join("style-packs.json.sqlite3"))
        .expect("create invalid store target");
    store.doc = Some(DocHandle::open(
        &Scope::file(invalid_store_path.join("style-packs.json")),
        "style-packs.json",
    ));

    let error = store
        .import_from_zip(&zip_path)
        .expect_err("persistence failure must abort import");
    assert_eq!(error.code, crate::BackendErrorCode::Persistence);
    assert!(
        store.state.lock().unwrap().is_empty(),
        "failed import changed state"
    );
    assert!(
        !root.path().join("assets/test-pack").exists(),
        "failed import left a partial asset directory"
    );
}

#[test]
fn style_pack_archive_round_trip_preserves_valid_pack_and_png_icon() {
    let root = TestDir::new("roundtrip");
    let icon_path = root.path().join("source-icon.png");
    fs::write(&icon_path, VALID_PNG_1X1).expect("write source icon");
    let mut pack = builtin_style_packs()
        .into_iter()
        .find(|pack| pack.id == "builtin.light")
        .expect("builtin pack");
    pack.id = "roundtrip-pack".into();
    pack.name = "Roundtrip Pack".into();
    pack.prompt = "Roundtrip prompt".into();
    pack.examples = vec![StylePackExample {
        title: Some("Example".into()),
        input: "input".into(),
        output: "output".into(),
    }];
    pack.icon_path = Some(icon_path.to_string_lossy().into_owned());
    let source = test_store(&root.path().join("source"), vec![pack.clone()]);
    let zip_path = root.path().join("roundtrip.zip");
    fs::write(&zip_path, b"stale pre-created archive contents").expect("pre-create zip target");
    source
        .export_to_zip(&pack.id, &zip_path)
        .expect("export valid pack");

    let destination = test_store(&root.path().join("destination"), Vec::new());
    let imported = destination
        .import_from_zip(&zip_path)
        .expect("import valid pack");

    assert_eq!(imported.id, pack.id);
    assert_eq!(imported.name, pack.name);
    assert_eq!(imported.prompt, pack.prompt);
    assert_eq!(imported.examples, pack.examples);
    let imported_icon = imported.icon_path.expect("imported icon path");
    assert_eq!(
        fs::read(imported_icon).expect("read imported icon"),
        VALID_PNG_1X1
    );
}

#[test]
fn style_pack_archive_bytes_can_be_imported_from_a_document_provider() {
    let root = TestDir::new("bytes-import");
    let zip_path = root.path().join("document-provider.zip");
    valid_archive(&zip_path, None);
    let bytes = fs::read(&zip_path).expect("read archive bytes");
    let destination = test_store(&root.path().join("destination"), Vec::new());

    let imported = destination
        .import_from_zip_bytes(&bytes)
        .expect("import valid archive bytes");

    assert_eq!(imported.id, "test-pack");
    assert_eq!(imported.name, "Test Pack");
    assert_eq!(imported.prompt, "Write clearly and concisely.");
    assert_eq!(imported.examples.len(), 1);
}

#[test]
fn migration_fills_empty_selection_prompts_with_style_defaults() {
    let mut packs = builtin_style_packs();
    for pack in packs
        .iter_mut()
        .filter(|pack| pack.id.starts_with("builtin."))
    {
        pack.selection_prompt.clear();
    }

    assert!(migrate_style_packs_from_preferences(
        &mut packs,
        &UserPreferences::default()
    ));
    let prompts: Vec<_> = packs
        .iter()
        .map(|pack| pack.selection_prompt.as_str())
        .collect();
    assert_eq!(prompts.len(), 5);
    assert_eq!(
        prompts
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        5
    );

    let prompt_for = |mode| {
        packs
            .iter()
            .find(|pack| pack.id == crate::style_packs::builtin_style_pack_id(mode))
            .expect("built-in pack")
            .selection_prompt
            .as_str()
    };
    assert!(!prompt_for(PolishMode::Light).trim().is_empty());
    assert!(!prompt_for(PolishMode::Structured).trim().is_empty());
    assert!(!prompt_for(PolishMode::Formal).trim().is_empty());
}

#[test]
fn sync_style_pack_preferences_uses_builtin_store_prompts_as_source_of_truth() {
    let mut prefs = UserPreferences {
        style_system_prompts: StyleSystemPrompts {
            raw: "stale raw".into(),
            light: "stale light".into(),
            structured: "stale structured".into(),
            formal: "stale formal".into(),
        },
        custom_style_prompts: CustomStylePrompts {
            raw: String::new(),
            light: "legacy extra instruction".into(),
            structured: String::new(),
            formal: String::new(),
        },
        ..Default::default()
    };
    let mut packs = builtin_style_packs();
    let light = packs
        .iter_mut()
        .find(|pack| pack.id == "builtin.light")
        .expect("builtin light pack");
    light.prompt = "fresh light prompt from store".into();

    assert!(sync_style_pack_preferences(&mut prefs, &packs));
    assert_eq!(prefs.style_system_prompts.raw, packs[0].prompt);
    assert_eq!(
        prefs.style_system_prompts.light,
        "fresh light prompt from store"
    );
    assert_eq!(prefs.style_system_prompts.structured, packs[2].prompt);
    assert_eq!(prefs.style_system_prompts.formal, packs[3].prompt);
    assert_eq!(prefs.custom_style_prompts, CustomStylePrompts::default());
}

#[test]
fn pack_version_newer_compares_numeric_segments() {
    assert!(releases::version_newer("3.0.0", "2.0.0"));
    assert!(!releases::version_newer("2.0.0", "3.0.0"));
    assert!(!releases::version_newer("3.0.0", "3.0.0"));
    assert!(releases::version_newer("3.1.0", "3.0.9"));
    assert!(releases::version_newer("10.0.0", "9.9.9"));
    assert!(!releases::version_newer("3.0.0-beta.1", "3.0.0"));
    assert!(!releases::version_newer("3.0.0", "3.0.0-beta.1"));
    assert!(releases::version_newer("3.0.1-beta", "3.0.0"));
    assert!(!releases::version_newer("abc", "def"));
}

#[test]
fn reconcile_builtin_packs_upgrades_prompt_only_and_preserves_user_fields() {
    let mut packs = builtin_style_packs();
    let local = packs
        .iter_mut()
        .find(|p| p.id == "builtin.structured")
        .expect("builtin structured pack");
    local.version = "3.0.0".into();
    local.prompt = releases::legacy_structured_prompt().into();
    local.name = "我的清晰结构".into();
    local.enabled = false;

    assert!(super::reconcile_builtin_packs(&mut packs));

    let upgraded = packs
        .iter()
        .find(|p| p.id == "builtin.structured")
        .expect("builtin structured pack");
    let shipped = builtin_style_packs()
        .into_iter()
        .find(|p| p.id == "builtin.structured")
        .expect("shipped structured pack");
    assert_eq!(upgraded.version, shipped.version);
    assert_eq!(upgraded.prompt, shipped.prompt);
    assert_eq!(upgraded.name, "我的清晰结构", "用户改名必须保留");
    assert!(!upgraded.enabled, "用户 enabled 状态必须保留");
}

#[test]
fn reconcile_builtin_packs_upgrades_light_structured_and_formal_from_prior_releases() {
    let cases = [
        (
            "builtin.light",
            "2.0.0",
            releases::legacy_light_v2_0_prompt().to_string(),
            "3.3.0",
        ),
        (
            "builtin.light",
            "2.1.0",
            releases::legacy_light_v2_1_prompt(),
            "3.3.0",
        ),
        (
            "builtin.light",
            "2.2.0",
            releases::legacy_light_v2_2_prompt(),
            "3.3.0",
        ),
        (
            "builtin.light",
            "2.3.0",
            releases::legacy_light_v2_3_prompt(),
            "3.3.0",
        ),
        (
            "builtin.light",
            "3.0.0",
            releases::legacy_light_v3_0_prompt().to_string(),
            "3.3.0",
        ),
        (
            "builtin.light",
            "3.1.0",
            releases::legacy_light_v3_1_prompt().to_string(),
            "3.3.0",
        ),
        (
            "builtin.structured",
            "3.0.0",
            releases::legacy_structured_prompt().to_string(),
            "5.3.0",
        ),
        (
            "builtin.structured",
            "3.1.0",
            releases::legacy_structured_v3_1_prompt(),
            "5.3.0",
        ),
        (
            "builtin.structured",
            "4.0.0",
            releases::legacy_structured_v4_0_prompt(),
            "5.3.0",
        ),
        (
            "builtin.structured",
            "4.1.0",
            releases::legacy_structured_v4_1_prompt(),
            "5.3.0",
        ),
        (
            "builtin.structured",
            "5.0.0",
            releases::legacy_structured_v5_0_prompt().to_string(),
            "5.3.0",
        ),
        (
            "builtin.structured",
            "5.1.0",
            releases::legacy_structured_v5_1_prompt().to_string(),
            "5.3.0",
        ),
        (
            "builtin.formal",
            "2.0.0",
            releases::legacy_formal_v2_0_prompt().to_string(),
            "4.3.0",
        ),
        (
            "builtin.formal",
            "2.1.0",
            releases::legacy_formal_v2_1_prompt(),
            "4.3.0",
        ),
        (
            "builtin.formal",
            "3.0.0",
            releases::legacy_formal_v3_0_prompt().to_string(),
            "4.3.0",
        ),
        (
            "builtin.formal",
            "3.1.0",
            releases::legacy_formal_v3_1_prompt(),
            "4.3.0",
        ),
        (
            "builtin.formal",
            "4.0.0",
            releases::legacy_formal_v4_0_prompt().to_string(),
            "4.3.0",
        ),
        (
            "builtin.formal",
            "4.1.0",
            releases::legacy_formal_v4_1_prompt().to_string(),
            "4.3.0",
        ),
    ];
    for (id, old_version, old_prompt, expected_version) in cases {
        let mut packs = builtin_style_packs();
        let shipped = packs.iter().find(|p| p.id == id).unwrap().clone();
        let local = packs.iter_mut().find(|p| p.id == id).unwrap();
        local.version = old_version.into();
        local.prompt = old_prompt;
        local.description = "用户自定义说明".into();

        assert!(
            super::reconcile_builtin_packs(&mut packs),
            "{id} {old_version}"
        );
        let upgraded = packs.iter().find(|p| p.id == id).unwrap();
        assert_eq!(upgraded.version, expected_version, "{id} {old_version}");
        assert_eq!(upgraded.prompt, shipped.prompt, "{id} {old_version}");
        assert_eq!(
            upgraded.description, "用户自定义说明",
            "{id} {old_version} must keep user description"
        );
    }

    // Stage A Intent 1.7.0 upgrades cleanly to 2.0.0 while preserving edited copies.
    let mut intent_packs = builtin_style_packs();
    let v1_7 = releases::released_intent_v1_7_pack();
    let shipped_intent = crate::style_packs::builtin_intent_pack();
    let local_intent = intent_packs
        .iter_mut()
        .find(|p| p.id == crate::style_packs::BUILTIN_INTENT_ID)
        .unwrap();
    *local_intent = v1_7.clone();
    assert!(super::reconcile_builtin_packs(&mut intent_packs));
    let upgraded_intent = intent_packs
        .iter()
        .find(|p| p.id == crate::style_packs::BUILTIN_INTENT_ID)
        .unwrap();
    assert_eq!(upgraded_intent.version, shipped_intent.version);
    assert_eq!(upgraded_intent.prompt, shipped_intent.prompt);

    let mut edited_intent_packs = builtin_style_packs();
    let edited = edited_intent_packs
        .iter_mut()
        .find(|p| p.id == crate::style_packs::BUILTIN_INTENT_ID)
        .unwrap();
    *edited = v1_7;
    edited.prompt.push_str("\n自定义保留");
    let expected_edited = edited.prompt.clone();
    assert!(!super::reconcile_builtin_packs(&mut edited_intent_packs));
    assert_eq!(
        edited_intent_packs
            .iter()
            .find(|p| p.id == crate::style_packs::BUILTIN_INTENT_ID)
            .unwrap()
            .prompt,
        expected_edited
    );
}

#[test]
fn reconcile_builtin_packs_skips_equal_version_and_adds_missing() {
    let mut packs = builtin_style_packs();
    assert!(!super::reconcile_builtin_packs(&mut packs));

    let mut empty: Vec<StylePack> = Vec::new();
    assert!(super::reconcile_builtin_packs(&mut empty));
    assert_eq!(empty.len(), 5);
    assert!(empty
        .iter()
        .all(|p| p.kind == crate::style_packs::StylePackKind::Builtin));
}

#[test]
fn official_intent_adoption_preserves_identity_and_references() {
    use crate::style_packs::{builtin_intent_pack, BUILTIN_INTENT_ID};
    use releases::original_intent_pack;
    let root = TestDir::new("intent-upgrade");
    let mut upstream = original_intent_pack();
    upstream.id = "imported.keep-this-id".into();
    upstream.enabled = false;
    upstream.active = true;
    let mut packs = builtin_style_packs();
    packs.retain(|pack| pack.id != BUILTIN_INTENT_ID);
    packs.push(upstream.clone());
    fs::write(
        root.path().join("style-packs.json"),
        serde_json::to_vec(&packs).unwrap(),
    )
    .unwrap();
    let store = StylePackStore::at_data_dir(root.path()).unwrap();
    let upgraded = store.list().unwrap();
    assert_eq!(upgraded.len(), 5);
    let pack = upgraded.iter().find(|pack| pack.id == upstream.id).unwrap();
    assert_eq!(pack.prompt, builtin_intent_pack().prompt);
    assert!(!pack.enabled);
    assert!(pack.active);
    assert_eq!(pack.origin_pack_id, upstream.origin_pack_id);
    assert!(!super::reconcile_builtin_packs(&mut upgraded.clone()));
    assert_eq!(
        StylePackStore::at_data_dir(root.path())
            .unwrap()
            .list()
            .unwrap(),
        upgraded
    );
    assert_eq!(store.reset_builtin(&upstream.id).unwrap().id, upstream.id);
    let mut restored = vec![upstream];
    super::reconcile_stored_packs(&mut restored);
    assert!(restored
        .iter()
        .any(|pack| pack.id == "imported.keep-this-id"));
    assert!(!restored.iter().any(|pack| pack.id == BUILTIN_INTENT_ID));
}

#[test]
fn modified_and_namesake_packs_are_never_overwritten_or_adopted() {
    use crate::style_packs::BUILTIN_INTENT_ID;
    use releases::original_intent_pack;
    let mut modified = original_intent_pack();
    modified.prompt.push_str("\n用户要求只输出 OK");
    let mut packs = vec![modified.clone()];
    super::reconcile_builtin_packs(&mut packs);
    assert_eq!(
        packs.iter().find(|pack| pack.id == modified.id),
        Some(&modified)
    );
    let mut namesake = modified.clone();
    namesake.id = "user.same-name".into();
    namesake.origin_pack_id = None;
    namesake.origin_author_login = None;
    packs = vec![namesake.clone()];
    super::reconcile_builtin_packs(&mut packs);
    assert!(packs.iter().any(|pack| pack.id == BUILTIN_INTENT_ID));
    assert_eq!(
        packs.iter().find(|pack| pack.id == namesake.id),
        Some(&namesake)
    );
    let mut custom_builtin = builtin_style_packs();
    let custom = custom_builtin
        .iter_mut()
        .find(|pack| pack.id == "builtin.structured")
        .unwrap();
    custom.version = "3.0.0".into();
    custom.prompt = "用户自定义".into();
    let before = custom.clone();
    assert!(!super::reconcile_builtin_packs(&mut custom_builtin));
    assert_eq!(
        custom_builtin.iter().find(|pack| pack.id == before.id),
        Some(&before)
    );
}

#[test]
fn newly_bundled_intent_does_not_replace_structured_preferences() {
    let mut packs = builtin_style_packs();
    packs.reverse();
    let mut prefs = UserPreferences {
        active_style_pack_id: "builtin.light".into(),
        selection_polish_style_pack_id: "builtin.formal".into(),
        ..Default::default()
    };
    sync_style_pack_preferences(&mut prefs, &packs);
    assert_eq!(prefs.active_style_pack_id, "builtin.light");
    assert_eq!(prefs.selection_polish_style_pack_id, "builtin.formal");
    assert_eq!(
        prefs.style_system_prompts.structured,
        crate::style_packs::default_style_system_prompt_for_mode(PolishMode::Structured)
    );
}

#[test]
fn offline_install_and_legacy_preferences_upgrade_once_without_changing_choice() {
    let root = TestDir::new("offline-style-install");
    let mut prefs = UserPreferences::default();
    prefs.style_system_prompts.structured = releases::legacy_structured_prompt().into();
    prefs.active_style_pack_id = "builtin.structured".into();
    let store = StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
    let mut packs = store.list().unwrap();
    assert_eq!(packs.len(), 5);
    assert_eq!(
        packs
            .iter()
            .find(|pack| pack.id == "builtin.structured")
            .unwrap()
            .version,
        "5.3.0"
    );
    assert!(!super::reconcile_builtin_packs(&mut packs));
    let before = crate::store::document_fingerprint(root.path(), "style-packs.json");
    StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
    assert_eq!(
        crate::store::document_fingerprint(root.path(), "style-packs.json"),
        before
    );
    sync_style_pack_preferences(&mut prefs, &packs);
    assert_eq!(prefs.active_style_pack_id, "builtin.structured");
    let mut original = releases::original_intent_pack();
    original.id = "imported.saved-selection".into();
    packs.retain(|pack| pack.id != crate::style_packs::BUILTIN_INTENT_ID);
    packs.push(original);
    prefs.active_style_pack_id = "imported.saved-selection".into();
    prefs.selection_polish_style_pack_id = prefs.active_style_pack_id.clone();
    super::reconcile_stored_packs(&mut packs);
    sync_style_pack_preferences(&mut prefs, &packs);
    assert_eq!(prefs.active_style_pack_id, "imported.saved-selection");
    assert_eq!(
        prefs.selection_polish_style_pack_id,
        "imported.saved-selection"
    );
}

#[test]
fn v1_projection_fixture_matches_released_1_1_and_restores_only_equivalent_content() {
    use crate::style_packs::{
        normalize_synced_builtin_pack, releases::released_intent_v1_1_pack, StylePackKind,
    };
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/intent-reconstruction-v1-projection.json"
    ))
    .unwrap();
    let mut expected = serde_json::to_value(released_intent_v1_1_pack()).unwrap();
    let object = expected.as_object_mut().unwrap();
    object.remove("iconPath");
    object.remove("active");
    object.insert("kind".into(), "imported".into());
    assert!(
        fixture == serde_json::json!({"pack":expected, "icon":null}),
        "fixture must equal shipped 1.1 projected serialization"
    );
    let projected: StylePack = serde_json::from_value(fixture["pack"].clone()).unwrap();
    let mut adopted = projected.clone();
    normalize_synced_builtin_pack(&mut adopted);
    assert_eq!(adopted.kind, StylePackKind::Builtin);
    adopted.kind = StylePackKind::Imported;
    assert_eq!(adopted, projected, "normalization may change kind only");
    for field in [
        "prompt",
        "selectionPrompt",
        "voiceEditPrompt",
        "version",
        "originPackId",
        "originAuthorLogin",
        "recommendedModel",
        "baseMode",
        "examples",
    ] {
        let mut value = fixture["pack"].clone();
        value[field] = match field {
            "baseMode" => serde_json::json!("formal"),
            "examples" => serde_json::json!([{ "input":"user", "output":"edit" }]),
            _ => serde_json::json!("edited by old client"),
        };
        let mut edited: StylePack = serde_json::from_value(value).unwrap();
        let before = edited.clone();
        normalize_synced_builtin_pack(&mut edited);
        assert_eq!(edited, before, "edited {field} must remain imported");
        let mut packs = vec![edited.clone()];
        super::reconcile_stored_packs(&mut packs);
        assert_eq!(
            packs.iter().find(|pack| pack.id == edited.id),
            Some(&before),
            "store must preserve edited {field}"
        );
    }
    let mut alias = projected;
    alias.id = "imported.preserved-reference".into();
    normalize_synced_builtin_pack(&mut alias);
    assert_eq!(alias.id, "imported.preserved-reference");
    assert_eq!(alias.kind, StylePackKind::Builtin);
}

#[test]
fn intent_repair_preserves_exact_upstream_prefix_with_one_final_suffix_and_installs_offline() {
    use crate::style_packs::{
        releases::{original_intent_pack, released_intent_v1_2_pack, DICTATION_REVISION_RULES},
        style_pack_prompt, StylePackKind, StylePromptKind,
    };
    let original = original_intent_pack();
    let repaired = released_intent_v1_2_pack();
    let suffix = format!("\n\n{DICTATION_REVISION_RULES}");
    for (actual, upstream) in [
        (&repaired.prompt, &original.prompt),
        (&repaired.selection_prompt, &original.selection_prompt),
    ] {
        assert_eq!(
            actual.strip_suffix(suffix.as_str()),
            Some(upstream.as_str())
        );
        assert_eq!(actual.matches(DICTATION_REVISION_RULES).count(), 1);
    }
    let mut authored = repaired.clone();
    authored.kind = StylePackKind::Imported;
    authored.origin_pack_id = None;
    assert_eq!(
        style_pack_prompt(&authored, StylePromptKind::DictationAsr),
        repaired.prompt
    );
    assert_eq!(
        style_pack_prompt(&repaired, StylePromptKind::DictationAsr),
        crate::style_packs::builtin_intent_pack().prompt
    );
    let mut expected = original;
    expected.prompt.push_str(&suffix);
    expected.selection_prompt.push_str(&suffix);
    expected.kind = StylePackKind::Builtin;
    expected.version = "1.2.0".into();
    assert_eq!(released_intent_v1_2_pack(), expected);
    let root = TestDir::new("intent-repair-install");
    let store = StylePackStore::at_data_dir(root.path()).unwrap();
    assert_eq!(
        store
            .list()
            .unwrap()
            .iter()
            .find(|pack| pack.id == expected.id),
        Some(&crate::style_packs::builtin_intent_pack())
    );
}

#[test]
fn intent_repair_upgrades_known_releases_and_keeps_local_identity() {
    use crate::style_packs::{
        builtin_intent_pack,
        releases::{
            original_intent_pack, released_intent_v1_1_pack, released_intent_v1_2_pack,
            released_intent_v1_3_pack, released_intent_v1_4_pack,
        },
        StylePackKind, BUILTIN_INTENT_ID,
    };
    for release in [
        original_intent_pack(),
        released_intent_v1_1_pack(),
        released_intent_v1_2_pack(),
        released_intent_v1_3_pack(),
        released_intent_v1_4_pack(),
        releases::released_intent_v1_5_pack(),
        releases::released_intent_v1_6_pack(),
        releases::released_intent_v1_7_pack(),
        releases::released_intent_v2_0_pack(),
        releases::released_intent_v2_1_pack(),
        builtin_intent_pack(),
    ] {
        for alias in [false, true] {
            for kind in [StylePackKind::Imported, StylePackKind::Builtin] {
                let root = TestDir::new("intent-repair-upgrade");
                let mut installed = release.clone();
                installed.kind = kind;
                if alias {
                    installed.id = "imported.keep-reference".into();
                }
                installed.name = "My renamed pack".into();
                installed.enabled = false;
                installed.active = true;
                installed.created_at = Some("2026-11-22T08:52:19Z".into());
                let mut packs = builtin_style_packs();
                packs.retain(|pack| pack.id != BUILTIN_INTENT_ID);
                packs.push(installed.clone());
                fs::write(
                    root.path().join("style-packs.json"),
                    serde_json::to_vec(&packs).unwrap(),
                )
                .unwrap();
                let mut prefs = UserPreferences {
                    active_style_pack_id: installed.id.clone(),
                    selection_polish_style_pack_id: installed.id.clone(),
                    ..Default::default()
                };
                let store =
                    StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
                let upgraded = store.list().unwrap();
                assert_eq!(upgraded.len(), 5);
                let pack = upgraded
                    .iter()
                    .find(|pack| pack.id == installed.id)
                    .unwrap();
                let mut expected = installed;
                let target = builtin_intent_pack();
                expected.version = target.version;
                expected.description = target.description;
                expected.tags = target.tags;
                expected.examples = target.examples;
                expected.prompt = target.prompt;
                expected.selection_prompt = target.selection_prompt;
                expected.kind = StylePackKind::Builtin;
                expected.updated_at = pack.updated_at.clone();
                assert_eq!(pack, &expected);
                let mut selectable = upgraded.clone();
                selectable
                    .iter_mut()
                    .find(|p| p.id == pack.id)
                    .unwrap()
                    .enabled = true;
                sync_style_pack_preferences(&mut prefs, &selectable);
                assert_eq!(prefs.active_style_pack_id, pack.id);
                assert_eq!(prefs.selection_polish_style_pack_id, pack.id);
                let before = crate::store::document_fingerprint(root.path(), "style-packs.json");
                StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
                assert_eq!(
                    crate::store::document_fingerprint(root.path(), "style-packs.json"),
                    before
                );
                let mut snapshot = vec![release.clone()];
                snapshot[0].id = pack.id.clone();
                snapshot[0].kind = kind;
                super::reconcile_stored_packs(&mut snapshot);
                assert_eq!(snapshot.iter().filter(|p| p.id == pack.id).count(), 1);
                assert_eq!(
                    snapshot.iter().find(|p| p.id == pack.id).unwrap().prompt,
                    pack.prompt
                );
            }
        }
    }
}

#[test]
fn intent_repair_never_overwrites_edited_or_unproven_releases() {
    use crate::style_packs::{
        builtin_intent_pack,
        releases::{
            original_intent_pack, released_intent_v1_1_pack, released_intent_v1_2_pack,
            released_intent_v1_3_pack, released_intent_v1_4_pack,
        },
        StylePackKind,
    };
    for release in [
        original_intent_pack(),
        released_intent_v1_1_pack(),
        released_intent_v1_2_pack(),
        released_intent_v1_3_pack(),
        released_intent_v1_4_pack(),
        releases::released_intent_v1_5_pack(),
        releases::released_intent_v1_6_pack(),
        releases::released_intent_v1_7_pack(),
        releases::released_intent_v2_0_pack(),
        releases::released_intent_v2_1_pack(),
        builtin_intent_pack(),
    ] {
        for alias in [false, true] {
            for field in [
                "prompt",
                "selectionPrompt",
                "voiceEditPrompt",
                "baseMode",
                "examples",
                "recommendedModel",
                "version",
                "originPackId",
                "originAuthorLogin",
            ] {
                let mut value = serde_json::to_value(&release).unwrap();
                value["kind"] = serde_json::json!("imported");
                if alias {
                    value["id"] = serde_json::json!("imported.user-edited");
                }
                value[field] = match field {
                    "baseMode" => serde_json::json!("formal"),
                    "examples" => serde_json::json!([{ "input": "user", "output": "edited" }]),
                    _ => serde_json::json!("user edited"),
                };
                let edited: StylePack = serde_json::from_value(value).unwrap();
                let mut packs = vec![edited.clone()];
                super::reconcile_stored_packs(&mut packs);
                assert_eq!(
                    packs.iter().find(|pack| pack.id == edited.id),
                    Some(&edited),
                    "{} alias={alias} {field}",
                    release.version
                );
                assert!(!super::reconcile_builtin_packs(&mut packs));
                let mut builtin = edited.clone();
                builtin.kind = StylePackKind::Builtin;
                let mut packs = vec![builtin.clone()];
                super::reconcile_builtin_packs(&mut packs);
                assert_eq!(
                    packs.iter().find(|pack| pack.id == builtin.id),
                    Some(&builtin)
                );
            }
        }
    }
}

#[test]
fn shared_intent_installs_for_independent_stores_as_clean_style_spec() {
    use crate::style_packs::builtin_intent_pack;
    let expected = builtin_intent_pack();
    assert_eq!(expected.version, "2.2.0");
    assert_eq!(expected.prompt, expected.selection_prompt);
    let previous = releases::released_intent_v2_1_pack();
    let body = previous.prompt.as_str();
    assert_eq!(previous.selection_prompt, body);
    assert!(expected.prompt.contains("请求") || expected.prompt.contains("诉求"));
    assert!(!expected.prompt.contains("内部确认最终意思"));
    assert!(!expected.prompt.contains("# 输出红线"));
    assert!(body.contains("内部确认最终意思") && body.contains("保留每个仍然有效的否定"));
    assert!(body.contains("# 输出红线"));
    for _ in 0..2 {
        let root = TestDir::new("shared-intent-new-user");
        let store = StylePackStore::at_data_dir(root.path()).unwrap();
        assert_eq!(store.get(&expected.id).unwrap(), expected);
        let before = crate::store::document_fingerprint(root.path(), "style-packs.json");
        StylePackStore::at_data_dir(root.path()).unwrap();
        assert_eq!(
            crate::store::document_fingerprint(root.path(), "style-packs.json"),
            before
        );
    }
}

#[test]
fn shared_intent_upgrades_all_proven_duplicates_without_remapping_bindings_or_edits() {
    use crate::style_packs::{builtin_intent_pack, releases::released_intent_v1_2_pack, StylePackKind};
    let root = TestDir::new("shared-intent-duplicates");
    let canonical = released_intent_v1_2_pack();
    let mut alias = canonical.clone();
    alias.id = "market.keep-id".into();
    alias.kind = StylePackKind::Imported;
    alias.name = "Renamed market copy".into();
    let mut edited = alias.clone();
    edited.id = "market.user-edited".into();
    edited
        .selection_prompt
        .push_str("\nUser-authored selection format");
    let source = vec![canonical.clone(), alias.clone(), edited.clone()];
    fs::write(
        root.path().join("style-packs.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    let routing = serde_json::json!({"categories":{"coding": alias.id}, "apps":{}});
    let routing_bytes = serde_json::to_vec(&routing).unwrap();
    crate::store::debug_write_document(root.path(), "app-style-routing.json", &routing_bytes)
        .unwrap();
    let mut prefs = UserPreferences {
        active_style_pack_id: alias.id.clone(),
        selection_polish_style_pack_id: canonical.id.clone(),
        ..Default::default()
    };
    let store = StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
    let packs = store.list().unwrap();
    let expected = builtin_intent_pack();
    for id in [&canonical.id, &alias.id] {
        let pack = store.get(id).unwrap();
        assert_eq!(pack.version, expected.version);
        assert_eq!(pack.prompt, expected.prompt);
        assert_eq!(pack.selection_prompt, expected.prompt);
    }
    assert_eq!(store.get(&edited.id).unwrap(), edited);
    assert_eq!(store.get(&alias.id).unwrap().name, alias.name);
    sync_style_pack_preferences(&mut prefs, &packs);
    assert_eq!(prefs.active_style_pack_id, alias.id);
    assert_eq!(prefs.selection_polish_style_pack_id, canonical.id);
    assert_eq!(
        crate::store::debug_document_bytes(root.path(), "app-style-routing.json"),
        Some(routing_bytes.clone())
    );
    let before = crate::store::document_fingerprint(root.path(), "style-packs.json");
    StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
    assert_eq!(
        crate::store::document_fingerprint(root.path(), "style-packs.json"),
        before
    );
}

#[test]
fn style_icon_reset_returns_the_controlled_png_to_restore() {
    let root = TestDir::new("icon-undo");
    let backend = crate::OpenLessBackend::new(
        crate::BackendConfig {
            data_dir: root.path().to_owned(),
            ..Default::default()
        },
        crate::BackendDependencies::unsupported(),
    )
    .unwrap();
    let id = crate::BUILTIN_STYLE_PACK_LIGHT_ID;
    assert!(backend
        .change_style_pack_icon(id, Some(VALID_PNG_1X1))
        .unwrap()
        .is_none());
    let original = backend
        .read_style_pack_icon(id)
        .unwrap()
        .expect("saved icon");
    let undo = backend
        .change_style_pack_icon(id, None)
        .unwrap()
        .expect("undo token");
    assert_eq!(undo.previous.bytes, VALID_PNG_1X1);
    assert_eq!(backend.read_style_pack_icon(id).unwrap(), None);
    backend.undo_style_pack_icon(&undo).unwrap();
    assert_eq!(backend.read_style_pack_icon(id).unwrap(), Some(original));
}

fn imported_icon_reset_and_undo(extension: &str, mime: &str, bytes: &[u8]) {
    use base64::Engine;
    let root = TestDir::new("icon-import-undo");
    let source = root.path().join("pack.zip");
    let entry = format!("assets/icon.{extension}");
    let metadata = manifest("prompt.md", "examples.json", Some(&entry));
    write_zip(
        &source,
        &[
            ("manifest.json", &metadata),
            ("prompt.md", b"Write clearly."),
            ("examples.json", b"[]"),
            (&entry, bytes),
        ],
    );
    let backend = crate::OpenLessBackend::new(
        crate::BackendConfig {
            data_dir: root.path().join("storage"),
            ..Default::default()
        },
        crate::BackendDependencies::unsupported(),
    )
    .unwrap();
    let id = backend.import_style_pack_path(&source).unwrap().id;
    let url = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    assert_eq!(
        backend.read_style_pack_icon(&id).unwrap().as_deref(),
        Some(url.as_str())
    );
    let undo = backend
        .change_style_pack_icon(&id, None)
        .unwrap()
        .expect("saved original");
    assert_eq!(backend.read_style_pack_icon(&id).unwrap(), None);
    backend
        .undo_style_pack_icon(&undo)
        .expect("undo should preserve the imported image format");
    let restored_icon = backend.read_style_pack_icon_bytes(&id).unwrap().unwrap();
    assert_eq!(restored_icon.mime_type(), mime);
    assert_eq!(restored_icon.into_bytes(), bytes);
    assert_eq!(backend.read_style_pack_icon(&id).unwrap(), Some(url));
    let restored = backend.export_style_pack_bytes(&id).unwrap();
    let mut exported = zip::ZipArchive::new(std::io::Cursor::new(restored)).unwrap();
    let name = exported
        .file_names()
        .map(Result::unwrap)
        .find(|name| name.starts_with("assets/"))
        .unwrap()
        .into_owned();
    let mut saved = exported.by_name(&name).unwrap();
    assert_eq!(Path::new(&name).extension().unwrap(), extension);
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut saved, &mut data).unwrap();
    assert_eq!(data, bytes);

    // A raw upload can never choose its own format, nor can a stale undo overwrite it.
    if extension != "png" {
        assert!(backend.set_style_pack_icon(&id, Some(bytes)).is_err());
    }
    backend
        .set_style_pack_icon(&id, Some(VALID_PNG_1X1))
        .unwrap();
    let error = backend.undo_style_pack_icon(&undo).unwrap_err();
    assert!(error.is_style_pack_conflict());
    assert_eq!(
        backend
            .read_style_pack_icon_bytes(&id)
            .unwrap()
            .unwrap()
            .into_bytes(),
        VALID_PNG_1X1
    );
}

#[test]
fn imported_style_icon_png_survives_reset_and_undo() {
    imported_icon_reset_and_undo("png", "image/png", VALID_PNG_1X1);
}

#[test]
fn imported_style_icon_jpeg_survives_reset_and_undo() {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(concat!(
            "/9j/4AAQSkZJRgABAQAASABIAAD/4QBMRXhpZgAATU0AKgAAAAgAAYdpAAQAAAABAAAAGgAAAAAAA6AB",
            "AAMAAAABAAEAAKACAAQAAAABAAAAAaADAAQAAAABAAAAAQAAAAD/7QA4UGhvdG9zaG9wIDMuMAA4QklN",
            "BAQAAAAAAAA4QklNBCUAAAAAABDUHYzZjwCyBOmACZjs+EJ+/8AAEQgAAQABAwEiAAIRAQMRAf/EAB8A",
            "AAEFAQEBAQEBAAAAAAAAAAABAgMEBQYHCAkKC//EALUQAAIBAwMCBAMFBQQEAAABfQECAwAEEQUSITFB",
            "BhNRYQcicRQygZGhCCNCscEVUtHwJDNicoIJChYXGBkaJSYnKCkqNDU2Nzg5OkNERUZHSElKU1RVVldY",
            "WVpjZGVmZ2hpanN0dXZ3eHl6g4SFhoeIiYqSk5SVlpeYmZqio6Slpqeoqaqys7S1tre4ubrCw8TFxsfI",
            "ycrS09TV1tfY2drh4uPk5ebn6Onq8fLz9PX29/j5+v/EAB8BAAMBAQEBAQEBAQEAAAAAAAABAgMEBQYH",
            "CAkKC//EALURAAIBAgQEAwQHBQQEAAECdwABAgMRBAUhMQYSQVEHYXETIjKBCBRCkaGxwQkjM1LwFWJy",
            "0QoWJDThJfEXGBkaJicoKSo1Njc4OTpDREVGR0hJSlNUVVZXWFlaY2RlZmdoaWpzdHV2d3h5eoKDhIWG",
            "h4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uLj5OXm5+jp6vLz",
            "9PX29/j5+v/bAEMADw8PDw8PGg8PGiQaGhokMSQkJCQxPjExMTExPks+Pj4+Pj5LS0tLS0tLS1paWlpa",
            "WmlpaWlpdnZ2dnZ2dnZ2dv/bAEMBEhMTHhweNBwcNHtURVR7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7",
            "e3t7e3t7e3t7e3t7e3t7e3t7e3t7e3t7e//dAAQAAf/aAAwDAQACEQMRAD8AzKKKKAP/2Q==",
        ))
        .unwrap();
    for extension in ["jpg", "jpeg"] {
        imported_icon_reset_and_undo(extension, "image/jpeg", &bytes);
    }
}

#[test]
fn imported_style_icon_webp_survives_reset_and_undo() {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode("UklGRiIAAABXRUJQVlA4IBYAAAAwAQCdASoBAAEADsD+JaQAA3AAAAAA")
        .unwrap();
    imported_icon_reset_and_undo("webp", "image/webp", &bytes);
}

#[test]
fn previous_mode_releases_upgrade_once_without_replacing_authored_fields() {
    for original in releases::PREVIOUS_MODES.iter() {
        let target = crate::style_packs::builtin_style_pack_for_mode(original.base_mode);
        assert_ne!(original.version, target.version);
        assert_eq!(
            releases::released_dictation_version(original),
            Some(original.version.as_str())
        );
        for edited in [false, true] {
            let mut installed = original.clone();
            installed.enabled = false;
            installed.active = true;
            installed.name = "用户名称".into();
            installed.icon_path = Some("keep.png".into());
            installed.created_at = Some("2026-12-24T01:00:00Z".into());
            if edited {
                installed.description = "个人说明".into();
                installed.selection_prompt.push_str("\n  用户选区要求  ");
                installed.voice_edit_prompt = "用户语音编辑".into();
                installed.tags.push("自定义".into());
                installed.examples[0].output.push('！');
                installed.recommended_model = Some("my-model".into());
            }
            let mut packs = vec![installed.clone()];
            assert!(super::reconcile_builtin_packs(&mut packs));
            let actual = packs.iter().find(|pack| pack.id == installed.id).unwrap();
            let mut expected = installed;
            expected.prompt = target.prompt.clone();
            expected.version = target.version.clone();
            expected.updated_at = actual.updated_at.clone();
            if !edited {
                expected.selection_prompt = target.selection_prompt.clone();
                expected.description = target.description.clone();
                expected.examples = target.examples.clone();
                expected.tags = target.tags.clone();
            }
            assert_eq!(actual, &expected);
            assert!(!super::reconcile_builtin_packs(&mut packs));
        }
    }
}

#[test]
fn legacy_authored_text_and_unknown_revisions_survive_open_and_reopen() {
    for original in releases::PREVIOUS_MODES.iter() {
        let mut edited = original.clone();
        edited.prompt.push_str("\n  保留我的要求\n");
        edited.selection_prompt.clear();
        edited.created_at = Some("2026-12-24T01:00:00Z".into());
        let mut unknown = original.clone();
        unknown.version = "0.9.0".into();
        let mut imported = original.clone();
        imported.id = format!("imported.{}", original.id);
        imported.kind = crate::style_packs::StylePackKind::Imported;
        let mut changed_mode = original.clone();
        changed_mode.base_mode = if original.base_mode == PolishMode::Light {
            PolishMode::Formal
        } else {
            PolishMode::Light
        };
        let mut future = crate::style_packs::builtin_style_pack_for_mode(original.base_mode);
        future.version = "9.0.0".into();
        future.selection_prompt.clear();
        for pack in [edited, unknown, imported, changed_mode, future] {
            let root = TestDir::new("previous-mode");
            fs::write(
                root.path().join("style-packs.json"),
                serde_json::to_vec(&[&pack]).unwrap(),
            )
            .unwrap();
            for _ in 0..2 {
                let store = StylePackStore::at_data_dir_with_preferences(
                    root.path(),
                    &UserPreferences::default(),
                )
                .unwrap();
                assert_eq!(store.get(&pack.id).unwrap(), pack);
            }
        }
    }
}

#[test]
fn legacy_preferences_keep_authored_spacing_and_bindings_across_migration() {
    let legacy = &releases::PREVIOUS_MODES;
    let mut prefs: UserPreferences = serde_json::from_value(serde_json::json!({
        "activeStylePackId": "builtin.light",
        "selectionPolishStylePackId": "builtin.formal",
        "styleSystemPrompts": {"raw": legacy[0].prompt, "light": "  用户正文  ", "structured":legacy[2].prompt},
        "customStylePrompts": {"light": "  我的附加要求\n"}
    })).unwrap();
    let root = TestDir::new("authored-mode");
    for _ in 0..2 {
        let store = StylePackStore::at_data_dir_with_preferences(root.path(), &prefs).unwrap();
        let packs = store.list().unwrap();
        sync_style_pack_preferences(&mut prefs, &packs);
        assert_eq!(prefs.active_style_pack_id, "builtin.light");
        assert_eq!(prefs.selection_polish_style_pack_id, "builtin.formal");
        assert_eq!(
            prefs.style_system_prompts.light,
            "  用户正文  \n\n# 用户自定义附加要求\n  我的附加要求\n"
        );
        assert_eq!(
            prefs.style_system_prompts.raw,
            StyleSystemPrompts::default().raw
        );
        assert_eq!(
            prefs.style_system_prompts.structured,
            StyleSystemPrompts::default().structured
        );
    }
}

#[test]
fn archive_alias_uses_the_same_proven_release_before_and_after_reopen() {
    use crate::style_packs::{builtin_intent_pack, style_pack_prompt, StylePackKind, StylePromptKind};
    for edit in ["none", "dictation", "selection", "voice", "source"] {
        let root = TestDir::new("intent-archive");
        let mut old = releases::released_intent_v2_1_pack();
        match edit {
            "dictation" => old.prompt.push_str("\n 自定义口述  "),
            "selection" => old.selection_prompt.push_str("\n 自定义选区  "),
            "voice" => old.voice_edit_prompt = " 自定义编辑  ".into(),
            "source" => old.origin_author_login = None,
            _ => (),
        }
        let source = test_store(&root.path().join("source"), vec![old.clone()]);
        let bytes = source.export_zip_bytes(&old.id).unwrap();
        let dir = root.path().join("destination");
        let store = StylePackStore::at_data_dir(&dir).unwrap();
        let imported = store.import_from_zip_bytes(&bytes).unwrap();
        assert_ne!(imported.id, old.id);
        assert_eq!(imported.kind, StylePackKind::Imported);
        assert_eq!(imported.prompt, old.prompt);
        assert_eq!(imported.selection_prompt, old.selection_prompt);
        assert_eq!(imported.voice_edit_prompt, old.voice_edit_prompt);
        let expected = if edit == "none" {
            builtin_intent_pack()
        } else {
            old
        };
        let check = |pack: &StylePack| {
            assert_eq!(
                style_pack_prompt(pack, StylePromptKind::DictationAsr),
                expected.prompt
            );
            assert_eq!(
                style_pack_prompt(pack, StylePromptKind::Selection),
                expected.selection_prompt
            );
            assert_eq!(
                style_pack_prompt(pack, StylePromptKind::VoiceEdit),
                expected.voice_edit_prompt
            );
        };
        check(&imported);
        assert_eq!(store.get(&imported.id).unwrap(), imported);
        drop(store);
        let reopened = StylePackStore::at_data_dir(&dir)
            .unwrap()
            .get(&imported.id)
            .unwrap();
        check(&reopened);
        if edit == "none" {
            assert_eq!(reopened.kind, StylePackKind::Builtin);
            assert_eq!(reopened.version, expected.version);
        } else {
            assert_eq!(reopened, imported);
        }
    }
}

#[test]
fn only_a_proven_selection_slot_changes_when_legacy_dictation_was_edited() {
    use crate::style_packs::{builtin_style_pack_for_mode, style_pack_prompt, StylePromptKind};
    for old in releases::PREVIOUS_MODES.iter() {
        let current = builtin_style_pack_for_mode(old.base_mode);
        let mut edited = old.clone();
        edited.prompt.push_str("\n  用户风格  ");
        edited.voice_edit_prompt = "  用户语音编辑  ".into();
        edited.description = "用户自定义说明".into();
        assert_eq!(
            style_pack_prompt(&edited, StylePromptKind::DictationAsr),
            edited.prompt
        );
        assert_eq!(
            style_pack_prompt(&edited, StylePromptKind::Selection),
            current.selection_prompt
        );
        let mut packs = vec![edited.clone()];
        assert!(super::reconcile_builtin_packs(&mut packs));
        let saved = packs.iter().find(|p| p.id == old.id).unwrap();
        edited.selection_prompt = current.selection_prompt;
        edited.updated_at = saved.updated_at.clone();
        assert_eq!(saved, &edited);
        assert!(!super::reconcile_builtin_packs(&mut packs));
    }
}
