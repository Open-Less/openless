//! File-only receipts for SDK-managed models. Catalog/status queries must not
//! initialize the vendor SDK merely to ask whether a download already exists.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Receipt {
    model_dir: PathBuf,
    files: Vec<(PathBuf, u64)>,
}

fn receipt_path(root: &Path, alias: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        !alias.is_empty()
            && alias
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "invalid native model alias"
    );
    Ok(root
        .join(".openless-installed")
        .join(format!("{alias}.json")))
}

pub fn record(root: &Path, alias: &str, model_dir: &Path) -> Result<()> {
    fn collect(dir: &Path, files: &mut Vec<(PathBuf, u64)>, depth: usize) -> Result<()> {
        anyhow::ensure!(
            depth < 32 && files.len() < 10000,
            "native model directory is too large"
        );
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_name() == ".openless-installed" {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                collect(&entry.path(), files, depth + 1)?;
            } else if kind.is_file() {
                files.push((entry.path(), entry.metadata()?.len()));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    if model_dir.is_file() {
        files.push((model_dir.to_path_buf(), std::fs::metadata(model_dir)?.len()));
    } else {
        collect(model_dir, &mut files, 0)?;
    }
    anyhow::ensure!(
        files.iter().any(|(_, size)| *size > 0),
        "native model has no downloaded files"
    );
    let path = receipt_path(root, alias)?;
    std::fs::create_dir_all(path.parent().context("receipt parent")?)?;
    // An interrupted write is treated as not installed, never as permission to load.
    std::fs::write(
        path,
        serde_json::to_vec(&Receipt {
            model_dir: model_dir.into(),
            files,
        })?,
    )?;
    Ok(())
}

pub fn installed_dir(root: &Path, alias: &str) -> Option<PathBuf> {
    let receipt: Receipt =
        serde_json::from_slice(&std::fs::read(receipt_path(root, alias).ok()?).ok()?).ok()?;
    if receipt.files.is_empty()
        || !receipt.files.iter().all(|(path, size)| {
            std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == *size)
        })
    {
        return None;
    }
    Some(receipt.model_dir)
}

pub fn forget(root: &Path, alias: &str) -> Result<()> {
    let path = receipt_path(root, alias)?;
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(Into::into),
    }
}

/// Resolve even a missing model directory through its existing ancestors, so
/// incomplete caches can be removed without granting authority through symlinks.
fn managed_model_path(root: &Path, path: &Path) -> Result<PathBuf> {
    anyhow::ensure!(path.is_absolute(), "native model path must be absolute");
    let root = root.canonicalize()?;
    let mut ancestor = path.to_path_buf();
    let mut missing = Vec::new();
    let mut canonical = loop {
        match std::fs::symlink_metadata(&ancestor) {
            Ok(_) => break ancestor.canonicalize()?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(
                    ancestor
                        .file_name()
                        .context("invalid native model path")?
                        .to_owned(),
                );
                ancestor = ancestor
                    .parent()
                    .context("native model path has no parent")?
                    .into();
            }
            Err(error) => return Err(error.into()),
        }
    };
    for component in missing.into_iter().rev() {
        canonical.push(component);
    }
    anyhow::ensure!(
        canonical != root && canonical.starts_with(&root),
        "refusing to delete a model outside its cache directory"
    );
    Ok(canonical)
}

/// Cold deletion is file-only; never create an SDK manager to remove a model.
pub fn remove(root: &Path, alias: &str) -> Result<()> {
    let bytes = match std::fs::read(receipt_path(root, alias)?) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    // Loading requires complete files; deletion only requires a safely owned
    // path. Keep the receipt on parse/path/delete failure so cleanup is retryable.
    let receipt: Receipt =
        serde_json::from_slice(&bytes).context("invalid native model receipt")?;
    let path = managed_model_path(root, &receipt.model_dir)?;
    let removed = match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    forget(root, alias)
}
