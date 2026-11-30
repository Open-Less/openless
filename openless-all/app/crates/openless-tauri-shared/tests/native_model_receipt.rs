use std::path::{Path, PathBuf};
use openless_tauri_shared::asr_local::native_model_receipt::*;
#[test]
fn receipt_checks_files_without_initializing_the_sdk() {
    let root =
        std::env::temp_dir().join(format!("openless-native-receipt-{}", uuid::Uuid::new_v4()));
    let model = root.join("cached/model");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("weights.onnx"), b"weights").unwrap();
    assert!(installed_dir(&root, "whisper-small").is_none());
    record(&root, "whisper-small", &model).unwrap();
    assert_eq!(installed_dir(&root, "whisper-small"), Some(model.clone()));
    remove(&root, "whisper-small").unwrap();
    assert!(!model.exists());
    assert!(installed_dir(&root, "whisper-small").is_none());
    assert!(record(&root, "../unsafe", &model).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir()
            .join(format!("openless-native-receipt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_receipt(root: &Path, model_dir: &Path) -> PathBuf {
    let path = root.join(".openless-installed/whisper-small.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "model_dir": model_dir,
            "files": [[model_dir.join("missing.onnx"), 42]],
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

#[test]
fn cold_delete_removes_missing_or_truncated_models_not_just_the_receipt() {
    for missing in [true, false] {
        let temp = Temp::new();
        let model = temp.0.join("cached/model");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::write(model.join("weights.onnx"), b"large weights").unwrap();
        let decoder = model.join("decoder.onnx");
        std::fs::write(&decoder, b"decoder weights").unwrap();
        record(&temp.0, "whisper-small", &model).unwrap();
        if missing {
            std::fs::remove_file(decoder).unwrap();
        } else {
            std::fs::write(decoder, b"short").unwrap();
        }
        assert!(installed_dir(&temp.0, "whisper-small").is_none());
        remove(&temp.0, "whisper-small").unwrap();
        assert!(
            !model.exists(),
            "incomplete weights must not remain on disk"
        );
        assert!(!temp.0.join(".openless-installed/whisper-small.json").exists());
    }
}

#[test]
fn cold_delete_forgets_a_directory_already_missing_with_its_parent() {
    let temp = Temp::new();
    let receipt = write_receipt(&temp.0, &temp.0.join("gone/model"));
    remove(&temp.0, "whisper-small").unwrap();
    assert!(!receipt.exists());
}

#[test]
fn cold_delete_rejects_cache_root_and_outside_paths_and_keeps_the_receipt() {
    let temp = Temp::new();
    let root = temp.0.join("cache");
    let outside = temp.0.join("other-app");
    std::fs::create_dir_all(&outside).unwrap();
    let preserved = outside.join("weights.onnx");
    std::fs::write(&preserved, b"keep").unwrap();
    for path in [root.clone(), outside.clone(), outside.join("gone/model")] {
        let receipt = write_receipt(&root, &path);
        assert!(remove(&root, "whisper-small").is_err());
        assert!(receipt.is_file(), "failed cleanup must remain retryable");
        assert!(preserved.is_file());
    }
}

#[cfg(unix)]
#[test]
fn cold_delete_rejects_a_symlink_outside_the_cache_even_if_files_are_missing() {
    let temp = Temp::new();
    let root = temp.0.join("cache");
    let outside = temp.0.join("other-app");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    let preserved = outside.join("weights.onnx");
    std::fs::write(&preserved, b"keep").unwrap();
    let linked = root.join("linked-model");
    std::os::unix::fs::symlink(&outside, &linked).unwrap();
    let receipt = write_receipt(&root, &linked);
    assert!(remove(&root, "whisper-small").is_err());
    assert!(receipt.is_file());
    assert!(preserved.is_file());
}

#[test]
fn cold_delete_reports_a_malformed_receipt_without_forgetting_it() {
    let temp = Temp::new();
    let receipt = write_receipt(&temp.0, &temp.0.join("model"));
    std::fs::write(&receipt, b"{interrupted").unwrap();
    assert!(remove(&temp.0, "whisper-small").is_err());
    assert!(receipt.is_file());
}

