//! Post-single-instance-lock data/cache/legacy-copy migration (Part 2 worker 2A).
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::Context;

use super::layout::{self, AppPaths, LegacyRoots, PathPlatform};

/// Inputs for the storage migration. Production resolves these from the real
/// `AppPaths` and the system legacy roots; tests inject `TempDir` paths only.
pub(crate) struct MigrationInputs {
    pub paths: AppPaths,
    pub legacy: LegacyRoots,
}

/// Runs after the process holds the single-instance lock and before local store,
/// logs or ReferenceStore open. Returns the effective data directory for this
/// session (normally `paths.data_dir`; legacy root only on transaction-core
/// migration failure where the source data is preserved).
pub(crate) fn prepare_desktop_storage(paths: &AppPaths) -> anyhow::Result<PathBuf> {
    prepare_desktop_storage_at(&MigrationInputs {
        paths: paths.clone(),
        legacy: legacy_roots(paths),
    })
}

/// The injectable pure-flow entry point: every filesystem access is relative
/// to the given paths, so tests drive it entirely with `TempDir` roots.
pub(crate) fn prepare_desktop_storage_at(inputs: &MigrationInputs) -> anyhow::Result<PathBuf> {
    let paths = &inputs.paths;
    let legacy = &inputs.legacy;
    std::fs::create_dir_all(&paths.data_dir)
        .with_context(|| format!("create data dir {}", paths.data_dir.display()))?;
    std::fs::create_dir_all(&paths.cache_dir)
        .with_context(|| format!("create cache dir {}", paths.cache_dir.display()))?;
    std::fs::create_dir_all(&paths.references_dir)
        .with_context(|| format!("create references dir {}", paths.references_dir.display()))?;
    std::fs::create_dir_all(&paths.remote_input_dir).with_context(|| {
        format!(
            "create remote input dir {}",
            paths.remote_input_dir.display()
        )
    })?;
    std::fs::create_dir_all(&paths.models_dir)
        .with_context(|| format!("create models dir {}", paths.models_dir.display()))?;
    #[cfg(target_os = "macos")]
    exclude_from_time_machine(&paths.models_dir);

    // 1. Move the long-term entries of the previous data root (Windows used to
    //    live in the roaming profile). A transaction-core failure keeps the
    //    legacy root as this session's data directory.
    let legacy_data_is_link = std::fs::symlink_metadata(&legacy.data_root)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    if legacy_data_is_link {
        log::warn!(
            "[persistence] legacy data root is a symbolic link, skipped: {}",
            legacy.data_root.display()
        );
    } else if !same_path(&legacy.data_root, &paths.data_dir) {
        match migrate_legacy_data_root(&legacy.data_root, &paths.data_dir) {
            Ok(()) => {
                // Only succeeds once the legacy root is genuinely empty.
                let _ = std::fs::remove_dir(&legacy.data_root);
            }
            Err(error) => {
                log::warn!(
                    "[persistence] legacy data root kept as the session data dir after a failed \
                     migration: {error}"
                );
                return Ok(legacy.data_root.clone());
            }
        }
    }

    // 2. Rebuildable caches of previous releases are deleted, never copied.
    for dir in &legacy.cache_dirs {
        clean_rebuildable_cache(dir);
    }

    // 3. The previous `config_dir` (browser pairings, TLS identity) merges
    //    into `data_dir/remote-input` without changing the file layout.
    merge_legacy_config_dir(
        &legacy.config_root,
        &paths.remote_input_dir,
        &paths.data_dir,
    );

    // 4. Previous dictation-reference copy roots are deleted only when they
    //    are provably OpenLess staging directories with no live lease.
    for root in &legacy.reference_roots {
        match openless_core::dictation_references::cleanup_legacy_copy_root(root) {
            Ok(Some(reason)) => {
                log::info!("[persistence] legacy reference copy {root:?} skipped: {reason}")
            }
            Ok(None) => {}
            Err(error) => log::warn!("[persistence] legacy reference copy cleanup: {error}"),
        }
    }

    Ok(paths.data_dir.clone())
}

/// The legacy roots for the real installation, derived from the resolved
/// `AppPaths` (the new roots are the injected bases of the legacy composer).
fn legacy_roots(paths: &AppPaths) -> LegacyRoots {
    let platform = platform();
    let home = paths.home_dir.clone();
    let (app_support, local_app_data, roaming_app_data) = match platform {
        PathPlatform::Mac => (
            parent_dir_or_home(&paths.data_dir, &home),
            home.clone(),
            home.clone(),
        ),
        PathPlatform::Windows => (
            home.clone(),
            parent_dir_or_home(&paths.data_dir, &home),
            layout::roaming_app_data_base(&home),
        ),
    };
    layout::compose_legacy_roots(
        platform,
        &home,
        &app_support,
        &local_app_data,
        &roaming_app_data,
    )
}

fn platform() -> PathPlatform {
    #[cfg(target_os = "macos")]
    return PathPlatform::Mac;
    #[cfg(windows)]
    return PathPlatform::Windows;
}

fn parent_dir_or_home(dir: &Path, home: &Path) -> PathBuf {
    dir.parent()
        .map(Path::to_path_buf)
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| home.to_path_buf())
}

/// Same location, comparing canonicalized paths when both sides exist.
fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Transaction-core files: losing or splitting these between roots would
/// corrupt a live session, so any failure aborts the whole root migration and
/// the legacy root keeps serving. `encrypted-sync` holds the sync gate state,
/// `openless.sqlite3*` the store database and `.store-revert-pending.json` the
/// revert marker; legacy per-store databases end in `.sqlite3`.
fn is_transaction_core(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return true;
    };
    name == "preferences.json"
        || name == "credentials.json"
        || name == ".store-revert-pending.json"
        || name == "encrypted-sync"
        || name == "openless.sqlite3"
        || name.starts_with("openless.sqlite3.")
        || name.ends_with(".sqlite3")
        || name.ends_with(".sqlite3-wal")
        || name.ends_with(".sqlite3-shm")
}

/// Moves every long-term entry of the legacy data root into the new root.
/// Rebuildable cache directories, the live session's `desktop.lock` and any
/// symbolic links are left behind. Transaction-core entries move last: if one
/// of them cannot be moved, the legacy root stays intact as the session data
/// root and everything already moved is simply relocated for the next run.
fn migrate_legacy_data_root(source: &Path, target: &Path) -> anyhow::Result<()> {
    let entries = match std::fs::read_dir(source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("read legacy data root {}", source.display()));
        }
    };
    let mut entries: Vec<std::fs::DirEntry> = entries
        .collect::<std::io::Result<Vec<_>>>()
        .with_context(|| format!("list legacy data root {}", source.display()))?;
    // Transaction-core files move last and every entry is moved atomically;
    // any failure aborts immediately and moves already-moved entries back so
    // the legacy root stays whole and keeps serving.
    entries.sort_by_key(|entry| is_transaction_core(&entry.file_name()));

    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new(); // (target, source)
    let attempt = |moved: &mut Vec<(PathBuf, PathBuf)>| -> anyhow::Result<()> {
        for entry in entries {
            let name = entry.file_name();
            if matches!(
                name.to_str(),
                Some("cache") | Some("Cache") | Some("activity-app-icons") | Some("desktop.lock")
            ) {
                continue;
            }
            if entry.file_type()?.is_symlink() {
                log::warn!(
                    "[persistence] skipping symbolic link in legacy data root: {name:?} in {}",
                    source.display()
                );
                continue;
            }
            let source_path = entry.path();
            let target_path = target.join(&name);
            match dir_state(&target_path) {
                // Absent, or an empty directory that rename may replace.
                None | Some(true) => {
                    move_dir_entry(&source_path, &target_path)?;
                    moved.push((target_path, source_path));
                }
                // The target already holds data: never overwrite, keep the source.
                Some(false) => {
                    log::warn!(
                        "[persistence] legacy data root entry left in place, target exists: {}",
                        target_path.display()
                    );
                }
            }
        }
        Ok(())
    };
    if let Err(error) = attempt(&mut moved) {
        for (target_path, source_path) in moved.into_iter().rev() {
            if let Err(rollback_error) = move_dir_entry(&target_path, &source_path) {
                log::error!(
                    "[persistence] rollback of {} failed: {rollback_error}",
                    target_path.display()
                );
            }
        }
        return Err(error);
    }
    Ok(())
}

/// `None` when absent, `Some(true)` for an empty directory, `Some(false)` for
/// anything else (files, symlinks, non-empty directories).
fn dir_state(path: &Path) -> Option<bool> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_dir() {
        return Some(false);
    }
    std::fs::read_dir(path)
        .ok()
        .map(|mut entries| entries.next().is_none())
}

/// Moves one directory entry into `target`. Symbolic links are rejected and
/// never followed. Prefers `fs::rename`; on any rename failure (typically
/// across volumes) copies through a hidden staging directory next to the
/// target, verifies the copied byte and file counts, then swaps it in and
/// removes the source (a failed source removal only warns).
fn move_dir_entry(source: &Path, target: &Path) -> anyhow::Result<()> {
    let metadata = std::fs::symlink_metadata(source)
        .with_context(|| format!("inspect {}", source.display()))?;
    anyhow::ensure!(
        !metadata.file_type().is_symlink(),
        "refusing to move symbolic link {}",
        source.display()
    );
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            // Only ancestors that do not exist yet get created, and the first
            // existing ancestor must be a real directory, so the target path
            // is never built through a symbolic link.
            for ancestor in parent.ancestors() {
                match std::fs::symlink_metadata(ancestor) {
                    Ok(meta) => {
                        anyhow::ensure!(
                            meta.is_dir(),
                            "target parent {} is not a directory",
                            ancestor.display()
                        );
                        break;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        return Err(error)
                            .with_context(|| format!("inspect {}", ancestor.display()));
                    }
                }
            }
            std::fs::create_dir_all(parent)
                .with_context(|| format!("prepare {}", parent.display()))?;
        }
    }
    match std::fs::symlink_metadata(target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Ok(meta) if meta.file_type().is_symlink() => {
            anyhow::bail!("target exists as a symbolic link: {}", target.display());
        }
        Ok(meta) if meta.is_dir() => {
            let empty = std::fs::read_dir(target).is_ok_and(|mut entries| entries.next().is_none());
            if !empty || std::fs::remove_dir(target).is_err() {
                anyhow::bail!("target already exists: {}", target.display());
            }
        }
        Ok(_) => anyhow::bail!("target already exists: {}", target.display()),
        Err(error) => {
            return Err(error).with_context(|| format!("inspect {}", target.display()));
        }
    }
    if std::fs::rename(source, target).is_ok() {
        return Ok(());
    }
    move_by_copy(source, target, &metadata)
}

struct CopyPlan {
    files: u64,
    bytes: u64,
}

fn move_by_copy(
    source: &Path,
    target: &Path,
    source_meta: &std::fs::Metadata,
) -> anyhow::Result<()> {
    let staging = target
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".openless-migrate-{}", uuid::Uuid::new_v4()));
    let result = stage_copy(source, source_meta, &staging)
        .and_then(|plan| verify_and_swap(&staging, target, &plan));
    if result.is_err() {
        // Clean up the half-written staging entry; the source is untouched.
        let _ = remove_tree(&staging);
    }
    result?;
    if let Err(error) = remove_tree(source) {
        log::warn!(
            "[persistence] moved {} but could not remove the source: {error}",
            source.display()
        );
    }
    Ok(())
}

fn stage_copy(
    source: &Path,
    source_meta: &std::fs::Metadata,
    staging: &Path,
) -> anyhow::Result<CopyPlan> {
    if source_meta.is_dir() {
        std::fs::create_dir(staging)
            .with_context(|| format!("create staging {}", staging.display()))?;
        let mut plan = CopyPlan { files: 0, bytes: 0 };
        copy_children(source, staging, &mut plan)?;
        Ok(plan)
    } else {
        let staged_bytes = std::fs::copy(source, staging)
            .with_context(|| format!("stage copy of {}", source.display()))?;
        Ok(CopyPlan {
            files: 1,
            bytes: staged_bytes,
        })
    }
}

fn copy_children(source: &Path, target: &Path, plan: &mut CopyPlan) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(source).with_context(|| format!("list {}", source.display()))? {
        let entry = entry.with_context(|| format!("entry in {}", source.display()))?;
        if entry.file_type()?.is_symlink() {
            continue;
        }
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&source_path)
            .with_context(|| format!("inspect {}", source_path.display()))?;
        if meta.is_dir() {
            std::fs::create_dir(&target_path)
                .with_context(|| format!("create {}", target_path.display()))?;
            copy_children(&source_path, &target_path, plan)?;
        } else if meta.is_file() {
            let copied = std::fs::copy(&source_path, &target_path)
                .with_context(|| format!("copy {}", source_path.display()))?;
            plan.files += 1;
            plan.bytes += copied;
        }
    }
    Ok(())
}

fn verify_and_swap(staging: &Path, target: &Path, plan: &CopyPlan) -> anyhow::Result<()> {
    let mut staged = CopyPlan { files: 0, bytes: 0 };
    measure(staging, &mut staged)
        .with_context(|| format!("verify staged copy {}", staging.display()))?;
    anyhow::ensure!(
        staged.files == plan.files && staged.bytes == plan.bytes,
        "staged copy {} has {} files / {} bytes, expected {} files / {} bytes",
        staging.display(),
        staged.files,
        staged.bytes,
        plan.files,
        plan.bytes
    );
    std::fs::rename(staging, target)
        .with_context(|| format!("swap staged copy into {}", target.display()))
}

fn measure(path: &Path, plan: &mut CopyPlan) -> anyhow::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_file() {
        plan.files += 1;
        plan.bytes += meta.len();
    } else if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            measure(&entry?.path(), plan)?;
        }
    }
    Ok(())
}

/// Deletes a tree without ever following or deleting symbolic links. Only
/// regular files and real directories are removed.
fn remove_tree(path: &Path) -> anyhow::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        !meta.file_type().is_symlink(),
        "refusing to delete symbolic link {}",
        path.display()
    );
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            remove_tree(&entry?.path())?;
        }
        std::fs::remove_dir(path)
            .with_context(|| format!("remove directory {}", path.display()))?;
    } else {
        std::fs::remove_file(path).with_context(|| format!("remove file {}", path.display()))?;
    }
    Ok(())
}

/// Empties a rebuildable cache directory: regular files and non-link
/// subdirectories are deleted, then the directory itself when empty.
/// Failures only log; the next start retries.
fn clean_rebuildable_cache(dir: &Path) {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return, // symlink or file: never touched
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            log::warn!("[persistence] legacy cache {}: {error}", dir.display());
            return;
        }
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            log::warn!("[persistence] legacy cache {}: {error}", dir.display());
            return;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_symlink() => {
                log::warn!(
                    "[persistence] legacy cache symbolic link left alone: {}",
                    path.display()
                );
            }
            Ok(kind) if kind.is_dir() => {
                let _ = remove_tree(&path);
            }
            Ok(_) => {
                let _ = std::fs::remove_file(&path);
            }
            Err(_) => {}
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Merges the legacy `config_dir` (browser pairings, TLS identity files) into
/// `data_dir/remote-input`, keeping the flat file layout the readers expect.
/// Identical files are consumed from the legacy directory; differing ones
/// keep the target file and leave the source in place with a warning. The
/// legacy directory itself is removed only once it is empty.
/// Only remote-input files ever lived in `config_dir`. Tauri/WebKit data (such
/// as `Local Storage` or `WebsiteData`) may share `Application Support/<id>`,
/// so unknown entries are never moved and keep the legacy directory alive.
const REMOTE_INPUT_FILES: [&str; 4] = [
    "remote-input-trusted-devices-v1.json",
    "remote-tls-identity-v1.json",
    "remote-cert-v4.der",
    "remote-key-v4.der",
];

fn merge_legacy_config_dir(source: &Path, target: &Path, data_dir: &Path) {
    if same_path(source, target) || same_path(source, data_dir) {
        return;
    }
    match std::fs::symlink_metadata(source) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
        Ok(_) => return,
        Err(_) => return,
    }
    for name in REMOTE_INPUT_FILES {
        let source_path = source.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&source_path) else {
            continue;
        };
        if !meta.is_file() || meta.file_type().is_symlink() {
            continue;
        }
        let target_path = target.join(name);
        match std::fs::symlink_metadata(&target_path) {
            Err(_) => {
                if let Err(error) = move_dir_entry(&source_path, &target_path) {
                    log::warn!(
                        "[persistence] could not merge legacy config entry {}: {error}",
                        source_path.display()
                    );
                }
            }
            Ok(_) => {
                if regular_files_equal(&source_path, &target_path) {
                    let _ = std::fs::remove_file(&source_path);
                } else {
                    log::warn!(
                        "[persistence] keeping existing {}, legacy config entry {} not merged",
                        target_path.display(),
                        source_path.display()
                    );
                }
            }
        }
    }
    // Only an empty legacy directory is removed.
    let _ = std::fs::remove_dir(source);
}

fn regular_files_equal(a: &Path, b: &Path) -> bool {
    let (Ok(meta_a), Ok(meta_b)) = (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b))
    else {
        return false;
    };
    if !meta_a.is_file() || !meta_b.is_file() || meta_a.len() != meta_b.len() {
        return false;
    }
    let (Ok(bytes_a), Ok(bytes_b)) = (std::fs::read(a), std::fs::read(b)) else {
        return false;
    };
    bytes_a == bytes_b
}

/// Marks the local ASR model cache as excluded from Time Machine backups via
/// `NSURL setResourceValue:forKey:error:` with `NSURLIsExcludedFromBackupKey`
/// (Apple's constant has exactly that string value). Failure only logs: the
/// exclusion is an optimization, not a startup requirement.
#[cfg(target_os = "macos")]
fn exclude_from_time_machine(dir: &Path) {
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject, Bool},
    };
    use objc2_foundation::NSString;
    let Some(path) = dir.to_str() else { return };
    autoreleasepool(|_| unsafe {
        let Some(url_class) = AnyClass::get("NSURL") else {
            return;
        };
        let ns_path = NSString::from_str(path);
        let url: *mut AnyObject = msg_send![url_class, fileURLWithPath: &*ns_path];
        if url.is_null() {
            return;
        }
        let Some(number_class) = AnyClass::get("NSNumber") else {
            return;
        };
        let one: *mut AnyObject = msg_send![number_class, numberWithBool: Bool::new(true)];
        let key = NSString::from_str("NSURLIsExcludedFromBackupKey");
        let excluded: Bool = msg_send![
            url,
            setResourceValue: one
            forKey: &*key
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        if excluded.is_false() {
            log::warn!(
                "[persistence] could not exclude {} from Time Machine backups",
                dir.display()
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::dictation_references::cleanup_legacy_copy_root as clean_legacy_copy_root;

    const REFERENCES_MANIFEST: &str = ".openless-copy.json";
    const REFERENCES_STARTUP_LOCK: &str = ".startup.lock";
    const REFERENCES_LEASES_DIR: &str = ".leases";

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("migration-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn inputs(paths: AppPaths, legacy: LegacyRoots) -> MigrationInputs {
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        std::fs::create_dir_all(&paths.cache_dir).unwrap();
        std::fs::create_dir_all(&paths.references_dir).unwrap();
        std::fs::create_dir_all(&paths.remote_input_dir).unwrap();
        std::fs::create_dir_all(&paths.models_dir).unwrap();
        MigrationInputs { paths, legacy }
    }

    fn window_paths(root: &Path) -> (AppPaths, LegacyRoots) {
        // Simulated Windows layout under one root: new data in
        // `local/<DIRECTORY>`, legacy data in `roaming/<DIRECTORY>`.
        let directory = crate::build_identity::DIRECTORY;
        let bundle = crate::build_identity::BUNDLE_ID;
        let local = root.join("local");
        let roaming = root.join("roaming");
        let paths = AppPaths {
            data_dir: local.join(directory),
            cache_dir: local.join(directory).join("Cache"),
            references_dir: local.join(directory).join("Cache").join("References"),
            models_dir: local.join(directory).join("models"),
            remote_input_dir: local.join(directory).join("remote-input"),
            home_dir: root.join("home"),
        };
        let legacy = LegacyRoots {
            data_root: roaming.join(directory),
            config_root: roaming.join(bundle),
            reference_roots: vec![local.join(directory).join("References").join("copy")],
            cache_dirs: vec![
                roaming.join(directory).join("cache"),
                roaming.join(directory).join("activity-app-icons"),
            ],
        };
        (paths, legacy)
    }

    fn mac_paths(root: &Path) -> (AppPaths, LegacyRoots) {
        let paths = AppPaths::for_test(&root.join("app"));
        let legacy = layout::compose_legacy_roots(
            PathPlatform::Mac,
            &paths.home_dir,
            paths.data_dir.parent().unwrap(),
            &paths.data_dir,
            &paths.data_dir,
        );
        (paths, legacy)
    }

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn windows_roaming_data_root_moves_into_local_and_drops_rebuildable_caches() {
        let root = temp_root("win-root");
        let (paths, legacy) = window_paths(&root);
        std::fs::create_dir_all(&legacy.data_root).unwrap();
        write(&legacy.data_root.join("preferences.json"), b"{}");
        write(&legacy.data_root.join("openless.sqlite3"), b"db");
        write(&legacy.data_root.join("openless.sqlite3-wal"), b"wal");
        std::fs::create_dir_all(legacy.data_root.join("models")).unwrap();
        write(&legacy.data_root.join("models").join("m.bin"), b"model");
        write(
            &legacy.data_root.join("cache").join("avatar.png"),
            b"png-bytes",
        );
        write(
            &legacy.data_root.join("activity-app-icons").join("a.png"),
            b"png-bytes",
        );
        write(&legacy.data_root.join("desktop.lock"), b"lock");

        let effective = prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert_eq!(
            effective,
            root.join("local").join(crate::build_identity::DIRECTORY)
        );
        let data = &effective;
        assert_eq!(std::fs::read(data.join("preferences.json")).unwrap(), b"{}");
        assert_eq!(std::fs::read(data.join("openless.sqlite3")).unwrap(), b"db");
        assert_eq!(
            std::fs::read(data.join("openless.sqlite3-wal")).unwrap(),
            b"wal"
        );
        assert_eq!(
            std::fs::read(data.join("models").join("m.bin")).unwrap(),
            b"model"
        );
        let new_cache = data.join("Cache");
        assert!(new_cache.is_dir());
        assert!(!new_cache.join("avatar.png").exists());
        assert!(!data.join("activity-app-icons").exists());
        let roaming = root.join("roaming").join(crate::build_identity::DIRECTORY);
        assert!(!roaming.join("cache").exists());
        assert!(!roaming.join("activity-app-icons").exists());
        assert_eq!(
            std::fs::read(roaming.join("desktop.lock")).unwrap(),
            b"lock"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn transaction_core_failure_keeps_the_legacy_root_serving() {
        let root = temp_root("win-core-failure");
        let (paths, legacy) = window_paths(&root);
        let legacy_root = legacy.data_root.clone();
        let data_dir = paths.data_dir.clone();
        let inputs = inputs(paths, legacy);
        // A read-only new data root makes every rename into it fail.
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(&data_dir).unwrap().permissions();
            permissions.set_mode(0o500);
            std::fs::set_permissions(&data_dir, permissions).unwrap();
        }
        std::fs::create_dir_all(&legacy_root).unwrap();
        write(&legacy_root.join("preferences.json"), b"{}");
        write(&legacy_root.join("models").join("m.bin"), b"model");

        let effective = prepare_desktop_storage_at(&inputs).unwrap();

        assert_eq!(effective, legacy_root.clone());
        assert_eq!(
            std::fs::read(legacy_root.join("preferences.json")).unwrap(),
            b"{}"
        );
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(&data_dir).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(&data_dir, permissions).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_config_dir_merges_into_remote_input_and_only_empties_are_removed() {
        let root = temp_root("config-merge");
        let (paths, legacy) = window_paths(&root);
        let config_root = legacy.config_root.clone();
        std::fs::create_dir_all(&config_root).unwrap();
        write(&config_root.join("remote-input-trusted-devices-v1.json"), b"devices");
        write(&config_root.join("remote-tls-identity-v1.json"), b"different");
        write(&config_root.join("unrelated-webview-data.txt"), b"webview");
        write(
            &paths.remote_input_dir.join("remote-tls-identity-v1.json"),
            b"current",
        );

        prepare_desktop_storage_at(&inputs(paths.clone(), legacy)).unwrap();

        assert_eq!(
            std::fs::read(
                paths
                    .remote_input_dir
                    .join("remote-input-trusted-devices-v1.json")
            )
            .unwrap(),
            b"devices"
        );
        assert_eq!(
            std::fs::read(paths.remote_input_dir.join("remote-tls-identity-v1.json")).unwrap(),
            b"current"
        );
        assert_eq!(
            std::fs::read(config_root.join("remote-tls-identity-v1.json")).unwrap(),
            b"different"
        );
        assert_eq!(
            std::fs::read(config_root.join("unrelated-webview-data.txt")).unwrap(),
            b"webview",
            "non-remote-input files in config_root are never moved"
        );
        assert!(config_root.is_dir(), "non-empty legacy config dir stays");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mac_legacy_roots_clean_the_previous_cache_locations_in_place() {
        let root = temp_root("mac-legacy");
        let (paths, legacy) = mac_paths(&root);
        write(&legacy.cache_dirs[0].join("thumb.png"), b"png");
        write(&legacy.cache_dirs[1].join("icon.png"), b"png");

        prepare_desktop_storage_at(&inputs(paths.clone(), legacy.clone())).unwrap();

        assert!(!legacy.cache_dirs[0].exists());
        assert!(!legacy.cache_dirs[1].exists());
        assert!(paths.data_dir.join("models").is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn identical_legacy_config_files_are_consumed_so_the_legacy_dir_disappears() {
        let root = temp_root("config-identical");
        let (paths, mut legacy) = window_paths(&root);
        let config = root.join("same-config");
        std::fs::create_dir_all(&config).unwrap();
        legacy.config_root = config.clone();
        write(&config.join("remote-tls-identity-v1.json"), b"same");
        write(
            &paths.remote_input_dir.join("remote-tls-identity-v1.json"),
            b"same",
        );

        prepare_desktop_storage_at(&inputs(paths.clone(), legacy)).unwrap();

        assert!(!config.exists());
        assert!(paths.remote_input_dir.join("remote-tls-identity-v1.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_with_credentials_in_parent_cleans_staging_but_keeps_lock_and_parent() {
        let root = temp_root("copy-credentials");
        let (paths, mut legacy) = mac_paths(&root);
        let openless = root.join(".openless");
        let copy = openless.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        legacy.reference_roots = vec![copy.clone()];
        write(&copy.join(".copy1.png"), b"png");
        write(
            &copy.join(".leases").join("run-550e8400-e29b-41d4-a716-446655440000.lease"),
            b"run-abc123",
        );
        write(&copy.join(".startup.lock"), b"");
        write(
            &copy.join(REFERENCES_MANIFEST),
            br#"{"owner":"openless.dictation-references.v1","created_ms":1}"#,
        );
        write(&openless.join("credentials.json"), b"secret");

        prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert!(!copy.join(".copy1.png").exists());
        assert!(!copy.join(REFERENCES_MANIFEST).exists());
        assert!(!copy.join(REFERENCES_LEASES_DIR).exists());
        assert!(copy.join(REFERENCES_STARTUP_LOCK).is_file());
        assert_eq!(
            std::fs::read(openless.join("credentials.json")).unwrap(),
            b"secret"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_with_unknown_files_is_untouched_without_a_manifest() {
        let root = temp_root("copy-unknown");
        let (paths, mut legacy) = mac_paths(&root);
        let copy = root.join(".openless").join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        legacy.reference_roots = vec![copy.clone()];
        write(&copy.join(".copy1.png"), b"png");
        write(&copy.join("credentials.json"), b"foreign");

        prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert_eq!(std::fs::read(copy.join(".copy1.png")).unwrap(), b"png");
        assert_eq!(
            std::fs::read(copy.join("credentials.json")).unwrap(),
            b"foreign"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_with_a_foreign_manifest_is_untouched() {
        let root = temp_root("copy-foreign-manifest");
        let (paths, mut legacy) = mac_paths(&root);
        let copy = root.join(".openless").join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        legacy.reference_roots = vec![copy.clone()];
        write(&copy.join(".copy1.png"), b"png");
        write(
            &copy.join(REFERENCES_MANIFEST),
            br#"{"owner":"someone.else","created_ms":1}"#,
        );

        prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert_eq!(std::fs::read(copy.join(".copy1.png")).unwrap(), b"png");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn legacy_copy_root_that_is_itself_a_symbolic_link_is_never_deleted() {
        let root = temp_root("copy-symlink-root");
        let (paths, mut legacy) = mac_paths(&root);
        let target = root.join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        let openless = root.join(".openless");
        std::fs::create_dir_all(&openless).unwrap();
        let copy = openless.join("copy");
        std::os::unix::fs::symlink(&target, &copy).unwrap();
        legacy.reference_roots = vec![copy.clone()];

        prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert!(copy.symlink_metadata().unwrap().file_type().is_symlink());
        assert!(target.is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_with_a_live_lease_is_skipped_until_the_lease_is_released() {
        let root = temp_root("copy-live-lease");
        let copy = root.join(".openless").join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy1.png"), b"png");
        let lease = copy.join(".leases").join("run-550e8400-e29b-41d4-a716-446655440000.lease");
        write(&lease, b"abc123");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lease)
            .unwrap();
        held.try_lock().unwrap();

        assert_eq!(clean_legacy_copy_root(&copy).unwrap(), Some("active lease"));
        assert!(copy.join(".copy1.png").exists());

        drop(held);
        assert_eq!(clean_legacy_copy_root(&copy).unwrap(), None);
        assert!(!copy.join(".copy1.png").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_removes_known_staging_but_preserves_startup_lock_and_parent() {
        let root = temp_root("copy-clean");
        let openless = root.join(".openless");
        let copy = openless.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy1.png"), b"png");
        write(&copy.join(".copy42.txt"), b"text");
        write(&copy.join(".leases").join("run-550e8400-e29b-41d4-a716-446655440000.lease"), b"abc123");
        write(&copy.join(".startup.lock"), b"");
        write(
            &copy.join(REFERENCES_MANIFEST),
            br#"{"owner":"openless.dictation-references.v1","created_ms":1}"#,
        );

        assert_eq!(clean_legacy_copy_root(&copy).unwrap(), None);

        assert!(!copy.join(".copy1.png").exists());
        assert!(!copy.join(".copy42.txt").exists());
        assert!(!copy.join(REFERENCES_MANIFEST).exists());
        assert!(!copy.join(REFERENCES_LEASES_DIR).exists());
        assert!(
            copy.join(REFERENCES_STARTUP_LOCK).is_file(),
            "flock anchor .startup.lock must never be unlinked"
        );
        assert!(openless.is_dir(), "parent ~/.openless is never removed");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_copy_root_only_removes_canonical_staging_names() {
        let root = temp_root("copy-canonical-names");
        let copy = root.join(".openless").join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy1.png"), b"png");
        write(&copy.join(".copy01.txt"), b"leading-zero");
        write(&copy.join("copy2.txt"), b"no-dot");
        write(&copy.join(".copyx.txt"), b"non-digit");

        assert_eq!(clean_legacy_copy_root(&copy).unwrap(), Some("unknown staging entry"));
        // Non-canonical names gate cleanup when there is no manifest: nothing is deleted.
        assert!(copy.join(".copy1.png").is_file());
        assert!(copy.join(".copy01.txt").is_file());
        assert!(copy.join("copy2.txt").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ignored_explorer_files_do_not_block_cleanup_but_survive_it() {
        let root = temp_root("copy-ds-store");
        let openless = root.join(".openless");
        let copy = openless.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy1.png"), b"png");
        write(&copy.join(".DS_Store"), b"explorer");

        assert_eq!(clean_legacy_copy_root(&copy).unwrap(), None);

        assert!(!copy.join(".copy1.png").exists());
        assert_eq!(std::fs::read(copy.join(".DS_Store")).unwrap(), b"explorer");
        assert!(copy.is_dir());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_entries_inside_the_legacy_copy_root_block_cleanup() {
        let root = temp_root("copy-symlink-entry");
        let copy = root.join(".openless").join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy1.png"), b"png");
        std::os::unix::fs::symlink(root.join("elsewhere"), copy.join(".leases")).unwrap();

        assert_eq!(
            clean_legacy_copy_root(&copy).unwrap(),
            Some("symbolic link entry")
        );
        assert!(copy.join(".copy1.png").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn windows_legacy_reference_copy_roots_are_cleaned() {
        let root = temp_root("win-copy");
        let (paths, legacy) = window_paths(&root);
        let copy = legacy.reference_roots[0].clone();
        std::fs::create_dir_all(&copy).unwrap();
        write(&copy.join(".copy7.png"), b"png");

        prepare_desktop_storage_at(&inputs(paths, legacy)).unwrap();

        assert!(!copy.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
