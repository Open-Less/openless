//! Default network-off IME recognizer package. Installation is explicit; runtime
//! inference never downloads weights, contacts a service, or edits the host.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::errors::{BackendError, BackendErrorCode};
use crate::model_store::{ModelCatalogEntry, ModelFile, ModelFileSelector, MODEL_READY_SENTINEL};
use crate::{LocalAsrRuntime, LocalAsrTarget};

pub const DEFAULT_MODEL_ID: &str = "zipformer-zh-14m-streaming";
const REPOSITORY: &str = "csukuangfj/sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23";

#[derive(Debug, Deserialize)]
pub struct PackageManifest {
    pub version: u32,
    pub license: String,
    pub sample_rate_hz: u32,
    pub files: Vec<ModelFile>,
}

pub fn default_manifest() -> &'static PackageManifest {
    static MANIFEST: OnceLock<PackageManifest> = OnceLock::new();
    MANIFEST.get_or_init(|| {
        serde_json::from_str(include_str!("ime-offline-asr-manifest.json"))
            .expect("built-in IME ASR package manifest")
    })
}

pub fn default_target() -> LocalAsrTarget {
    LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, DEFAULT_MODEL_ID)
        .expect("built-in IME ASR target")
}

pub(crate) fn catalog_entry() -> ModelCatalogEntry {
    ModelCatalogEntry {
        target: default_target(),
        repository: REPOSITORY.into(),
        modelscope_repository: None,
        display_name: "Zipformer 14M Chinese (IME · Offline Streaming)".into(),
        family: "zipformer".into(),
        // Sherpa calls streaming decoding 'online'; no network is involved.
        mode: "online".into(),
        languages: vec!["zh".into()],
        selector: ModelFileSelector::Pinned(default_manifest().files.clone()),
    }
}

/// A validated installation in app-private storage. The host must keep this
/// generation immutable and alive while constructing/using the recognizer.
#[derive(Debug)]
pub struct VerifiedPackage(PathBuf);

impl VerifiedPackage {
    /// Run on a preparation worker, not on the key/recording-start path. Use the
    /// ModelStore installer for download, staging, hash checks and atomic publish.
    pub fn open(directory: &Path) -> Result<Self, BackendError> {
        verify(directory, &default_manifest().files)?;
        Ok(Self(directory.to_path_buf()))
    }

    pub fn directory(&self) -> &Path {
        &self.0
    }
}

fn verify(directory: &Path, files: &[ModelFile]) -> Result<(), BackendError> {
    let invalid = || {
        BackendError::new(
            BackendErrorCode::InvalidArgument,
            "invalid IME ASR installation",
        )
    };
    if !crate::fs_ops::is_dir(directory)
        || !crate::fs_ops::is_file(directory.join(MODEL_READY_SENTINEL))
    {
        return Err(invalid());
    }
    for file in files {
        let path = directory.join(&file.path);
        if !crate::fs_ops::metadata(&path)
            .is_ok_and(|m| m.is_file() && m.len() == file.size_bytes)
            || file.sha256.as_deref() != Some(crate::model_store::sha256_file(&path)?.as_str())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Platform-owned sherpa-onnx adapter. Prepare/cache weights outside the IME
/// hot path. Missing engine/model is an error, not permission to use system or
/// cloud recognition. Each capture owns its own decoder state.
pub trait OfflineImeBackend {
    fn start(&self, package: &VerifiedPackage) -> Result<Box<dyn OfflineImeStream>, BackendError>;
}

/// Full-source snapshot, never a delta. Coverage uses the original capture's
/// sample clock (map any resampling/VAD first); PCM accepted by the decoder is
/// not evidence that its text covers those samples. With no alignment, emit
/// `ime_speech::Event::UnalignedHypothesis` and leave the audio gap explicit.
pub struct OfflineImeDraft {
    pub text: String,
    pub coverage: Option<Range<u64>>,
}

/// Feed signed 16-bit mono PCM in capture order at the manifest sample rate.
/// Results are draft snapshots, not deltas or host-write commands. The caller
/// stamps them with the capture's scope/generation before passing them to Core.
/// Dropping the stream cancels it; `finish` drains it exactly once.
pub trait OfflineImeStream {
    fn accept_pcm(&mut self, samples: &[i16]) -> Result<Option<OfflineImeDraft>, BackendError>;
    fn finish(self: Box<Self>) -> Result<OfflineImeDraft, BackendError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn default_package_uses_shared_pinned_streaming_catalog() {
        let manifest = default_manifest();
        assert_eq!(manifest.version, 1);
        assert_eq!(manifest.license, "Apache-2.0");
        assert_eq!(manifest.sample_rate_hz, 16_000);
        assert_eq!(
            manifest
                .files
                .iter()
                .map(|file| file.size_bytes)
                .sum::<u64>(),
            30_975_688
        );
        assert!(manifest.files.iter().all(|file| file
            .sha256
            .as_ref()
            .is_some_and(|hash| hash.len() == 64 && hex::decode(hash).is_ok())));
        let target = default_target();
        assert_eq!(
            target.sherpa_family(),
            Some(crate::SherpaModelFamily::Zipformer)
        );
        assert_eq!(
            target.sherpa_execution_mode(),
            Some(crate::LocalAsrExecutionMode::Online)
        );
        let catalog = crate::model_store::ModelCatalog::standard();
        let entry = catalog.find(target.runtime, target.model_id()).unwrap();
        assert!(
            matches!(&entry.selector, ModelFileSelector::Pinned(files) if files == &manifest.files)
        );
    }

    #[test]
    fn verifies_bytes_not_just_sizes_and_ready_marker() {
        let dir = std::env::temp_dir().join(format!("openless-ime-asr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("tokens.txt");
        let files = [ModelFile {
            path: "tokens.txt".into(),
            url: String::new(),
            size_bytes: 4,
            sha256: Some(hex::encode(Sha256::digest(b"good"))),
        }];
        std::fs::write(&path, b"good").unwrap();
        assert!(verify(&dir, &files).is_err());
        std::fs::write(dir.join(MODEL_READY_SENTINEL), b"ready\n").unwrap();
        assert!(verify(&dir, &files).is_ok());
        std::fs::write(&path, b"evil").unwrap();
        assert!(verify(&dir, &files).is_err());
        std::fs::remove_file(path).unwrap();
        assert!(verify(&dir, &files).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
