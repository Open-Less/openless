//! Cross-platform model manifest, downloads, and cache state.
//! Hosts supply the network transport.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{future::BoxFuture, StreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domains::{LocalAsrModel, LocalAsrModelCard, LocalAsrRemoteFile, LocalAsrRemoteInfo};
use crate::errors::{BackendError, BackendErrorCode};
use crate::local_asr_catalog::{
    LocalAsrMirror, LocalAsrRuntime, LocalAsrTarget, SHERPA_ZIPFORMER_ZH_14M_ID,
};

pub const MODEL_READY_SENTINEL: &str = ".openless-model-ready";
pub const MODEL_PARTIAL_INDEX: &str = ".partial.idx";
const MODEL_RELOCATION_JOURNAL: &str = ".openless-model-relocation.json";
pub const DEFAULT_MODEL_CHUNK_BYTES: u64 = 32 * 1024 * 1024;
pub const DEFAULT_MODEL_MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
pub const DEFAULT_MODEL_MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub const DEFAULT_MODEL_METADATA_BYTES: u64 = 8 * 1024 * 1024;
pub const DEFAULT_MODEL_MAX_RETRIES: u8 = 4;
const PARTIAL_INDEX_VERSION: u8 = 1;
const MODELSCOPE_BASE_URL: &str = "https://modelscope.cn";

pub fn model_mirror_base(
    mirror: crate::local_asr_catalog::LocalAsrMirror,
) -> Result<&'static str, BackendError> {
    match mirror {
        crate::local_asr_catalog::LocalAsrMirror::Huggingface => Ok("https://huggingface.co"),
        crate::local_asr_catalog::LocalAsrMirror::HfMirror => Ok("https://hf-mirror.com"),
        crate::local_asr_catalog::LocalAsrMirror::Modelscope => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "ModelScope uses its own repository API",
        )),
        crate::local_asr_catalog::LocalAsrMirror::GithubRelease => Err(BackendError::new(
            BackendErrorCode::Unsupported,
            "GitHub release models use their catalog URL rather than a Hugging Face mirror",
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelTransportRequest {
    pub url: String,
    /// Inclusive byte range. `None` requests the complete object.
    pub range: Option<(u64, u64)>,
    pub max_response_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelContentRange {
    pub start: u64,
    pub end: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelHttpMetadata {
    pub content_length: Option<u64>,
    pub content_range: Option<ModelContentRange>,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelTransportResponse {
    pub status: u16,
    pub bytes: Vec<u8>,
    pub metadata: ModelHttpMetadata,
}

pub trait ModelTransport: Send + Sync {
    fn request(
        &self,
        request: ModelTransportRequest,
    ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>>;
}

#[derive(Clone, Default)]
pub struct ReqwestModelTransport;

impl ReqwestModelTransport {
    pub fn new() -> Result<Self, BackendError> {
        Ok(Self)
    }
}

impl ModelTransport for ReqwestModelTransport {
    fn request(
        &self,
        request: ModelTransportRequest,
    ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>> {
        let client = crate::net::model_http();
        Box::pin(async move {
            let mut builder = client.get(&request.url);
            if let Some((start, end)) = request.range {
                builder = builder.header(reqwest::header::RANGE, format!("bytes={start}-{end}"));
            }
            let response = builder.send().await.map_err(|error| {
                BackendError::new(BackendErrorCode::Provider, error.to_string()).retryable(true)
            })?;
            let status = response.status().as_u16();
            let metadata = ModelHttpMetadata {
                content_length: response.content_length(),
                content_range: response
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|value| value.to_str().ok())
                    .and_then(parse_content_range),
                link: response
                    .headers()
                    .get(reqwest::header::LINK)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_string),
            };
            if metadata
                .content_length
                .is_some_and(|length| length > request.max_response_bytes)
            {
                return Err(invalid("model response exceeds the configured size limit"));
            }
            let mut bytes = Vec::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|error| {
                    BackendError::new(BackendErrorCode::Provider, error.to_string()).retryable(true)
                })?;
                if bytes.len() as u64 + chunk.len() as u64 > request.max_response_bytes {
                    return Err(invalid("model response exceeds the configured size limit"));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(ModelTransportResponse {
                status,
                bytes,
                metadata,
            })
        })
    }
}

fn parse_content_range(value: &str) -> Option<ModelContentRange> {
    let value = value.strip_prefix("bytes ")?;
    let (range, total) = value.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    Some(ModelContentRange {
        start: start.parse().ok()?,
        end: end.parse().ok()?,
        total: total.parse().ok()?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFile {
    pub path: String,
    pub url: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelManifest {
    pub target: LocalAsrTarget,
    pub repository: String,
    pub files: Vec<ModelFile>,
    pub total_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<ModelArchiveSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelArchiveSpec {
    pub file_path: String,
    pub root_dir: String,
    pub required_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCatalogEntry {
    pub target: LocalAsrTarget,
    pub repository: String,
    pub modelscope_repository: Option<String>,
    pub display_name: String,
    pub family: String,
    pub mode: String,
    pub languages: Vec<String>,
    pub selector: ModelFileSelector,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFileMapping {
    pub remote_path: String,
    pub local_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelFileSelector {
    /// Revision-pinned artifacts, including non-Hugging Face Core ML bundles.
    Pinned(Vec<ModelFile>),
    QwenRepository,
    Exact(Vec<ModelFileMapping>),
    Native,
    Archive {
        url: String,
        root_dir: String,
        size_bytes: u64,
        sha256: String,
        required_paths: Vec<String>,
    },
}

impl ModelFileSelector {
    fn local_path(&self, remote_path: &str) -> Option<String> {
        match self {
            Self::QwenRepository if qwen_model_file(remote_path) => Some(remote_path.to_string()),
            Self::Exact(files) => files
                .iter()
                .find(|file| file.remote_path == remote_path)
                .map(|file| file.local_path.clone()),
            Self::Pinned(_) | Self::Native | Self::Archive { .. } | Self::QwenRepository => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelCatalog {
    entries: Vec<ModelCatalogEntry>,
}

impl Default for ModelCatalog {
    fn default() -> Self {
        Self::standard()
    }
}

impl ModelCatalog {
    pub fn standard() -> Self {
        let mut entries = Vec::new();
        let mut add = |runtime,
                       id: &str,
                       repository: &str,
                       modelscope_repository: Option<&str>,
                       display_name: &str,
                       family: &str,
                       mode: &str,
                       languages: &[&str],
                       selector| {
            entries.push(ModelCatalogEntry {
                target: LocalAsrTarget::parse(runtime, id).expect("built-in model id"),
                repository: repository.into(),
                modelscope_repository: modelscope_repository.map(str::to_string),
                display_name: display_name.into(),
                family: family.into(),
                mode: mode.into(),
                languages: languages
                    .iter()
                    .map(|language| (*language).into())
                    .collect(),
                selector,
            });
        };
        for (id, repository) in [
            ("qwen3-asr-0.6b", "Qwen/Qwen3-ASR-0.6B"),
            ("qwen3-asr-1.7b", "Qwen/Qwen3-ASR-1.7B"),
        ] {
            add(
                LocalAsrRuntime::Generic,
                id,
                repository,
                Some(repository),
                id,
                "qwen3",
                "offline",
                &["multi"],
                ModelFileSelector::QwenRepository,
            );
        }
        for (id, file) in [
            ("whisper-base", "ggml-base.bin"),
            ("whisper-small", "ggml-small.bin"),
            ("whisper-medium", "ggml-medium.bin"),
            ("whisper-large-v3", "ggml-large-v3.bin"),
            ("whisper-large-v3-turbo", "ggml-large-v3-turbo.bin"),
            ("whisper-large-v3-turbo-q5", "ggml-large-v3-turbo-q5_0.bin"),
        ] {
            add(
                LocalAsrRuntime::Generic,
                id,
                "ggerganov/whisper.cpp",
                None,
                id,
                "whisper",
                "offline",
                &["multi"],
                exact(&[(file, file)]),
            );
        }
        for id in [
            "whisper-small",
            "whisper-medium",
            "whisper-large-v3-turbo",
            "whisper-base",
            "whisper-tiny",
        ] {
            add(
                LocalAsrRuntime::Foundry,
                id,
                "microsoft/whisper",
                None,
                id,
                "whisper",
                "offline",
                &["multi"],
                ModelFileSelector::Native,
            );
        }
        for (id, repository, display_name, languages, files) in [
            (
                "sense-voice-small-zh",
                "csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17",
                "SenseVoice Small (zh/en/ja/ko/yue)",
                &["zh", "en", "ja", "ko", "yue"][..].as_ref(),
                &[
                    ("model.int8.onnx", "model.int8.onnx"),
                    ("tokens.txt", "tokens.txt"),
                ][..],
            ),
            (
                "paraformer-zh",
                "csukuangfj/sherpa-onnx-paraformer-zh-2024-03-09",
                "Paraformer (zh)",
                &["zh"][..].as_ref(),
                &[
                    ("model.int8.onnx", "model.int8.onnx"),
                    ("tokens.txt", "tokens.txt"),
                ][..],
            ),
            (
                "whisper-small-multi",
                "csukuangfj/sherpa-onnx-whisper-small",
                "Whisper Small (multilingual)",
                &["multi"][..].as_ref(),
                &[
                    ("small-encoder.int8.onnx", "encoder.int8.onnx"),
                    ("small-decoder.int8.onnx", "decoder.int8.onnx"),
                    ("small-tokens.txt", "tokens.txt"),
                ][..],
            ),
            (
                "whisper-large-v3-multi",
                "csukuangfj/sherpa-onnx-whisper-large-v3",
                "Whisper Large V3 (multilingual)",
                &["multi"][..].as_ref(),
                &[
                    ("large-v3-encoder.int8.onnx", "encoder.int8.onnx"),
                    ("large-v3-decoder.int8.onnx", "decoder.int8.onnx"),
                    ("large-v3-tokens.txt", "tokens.txt"),
                ][..],
            ),
            (
                "zipformer-bilingual-zh-en-streaming",
                "csukuangfj/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20",
                "Zipformer Streaming bilingual (zh/en)",
                &["zh", "en"][..].as_ref(),
                &[
                    (
                        "encoder-epoch-99-avg-1.int8.onnx",
                        "encoder-epoch-99-avg-1.int8.onnx",
                    ),
                    ("decoder-epoch-99-avg-1.onnx", "decoder-epoch-99-avg-1.onnx"),
                    (
                        "joiner-epoch-99-avg-1.int8.onnx",
                        "joiner-epoch-99-avg-1.int8.onnx",
                    ),
                    ("tokens.txt", "tokens.txt"),
                ][..],
            ),
        ] {
            let target = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, id)
                .expect("built-in Sherpa model id");
            let family = target
                .sherpa_family()
                .expect("Sherpa model family")
                .as_str();
            let mode = target
                .sherpa_execution_mode()
                .expect("Sherpa execution mode")
                .as_str();
            add(
                LocalAsrRuntime::SherpaOnnx,
                id,
                repository,
                None,
                display_name,
                family,
                mode,
                languages,
                exact(files),
            );
        }
        let qwen_sherpa = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "qwen3-asr-0.6b-int8")
            .expect("built-in Sherpa Qwen model id");
        add(
            LocalAsrRuntime::SherpaOnnx,
            "qwen3-asr-0.6b-int8",
            "",
            None,
            "Qwen3-ASR 0.6B INT8",
            qwen_sherpa
                .sherpa_family()
                .expect("Sherpa model family")
                .as_str(),
            qwen_sherpa
                .sherpa_execution_mode()
                .expect("Sherpa execution mode")
                .as_str(),
            &["multi"],
            ModelFileSelector::Archive {
                url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25.tar.bz2".into(),
                root_dir: "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25".into(),
                size_bytes: 878_702_423,
                sha256: "393f8a14e2f5fb96746aaab342997a40641001fbd5bf9592a080a8329178ee96".into(),
                required_paths: vec![
                    "conv_frontend.onnx".into(),
                    "encoder.int8.onnx".into(),
                    "decoder.int8.onnx".into(),
                    "tokenizer/tokenizer.json".into(),
                ],
            },
        );
        let repository = "csukuangfj/sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23";
        let revision = "204ad334e2e683fd295359930cc16fc0432a23ac";
        // Apache-2.0, 16 kHz mono. 'online' is Sherpa's streaming decoder mode.
        let files = [
            (
                "encoder-epoch-99-avg-1.int8.onnx",
                21_621_684,
                "1c556ea57cec304e55ec4b72e52c1cc098bb01476ed7d90f3de939fe126487b1",
            ),
            (
                "decoder-epoch-99-avg-1.onnx",
                7_509_745,
                "5ee0f03a2768ff1d5c83ef3a493243c7935d316cd41280037b14783a3467cc78",
            ),
            (
                "joiner-epoch-99-avg-1.int8.onnx",
                1_795_562,
                "a7cf9d82757bdcf786059454495a9ca95e4bd7347f72473fc08d794475c36169",
            ),
            (
                "tokens.txt",
                48_697,
                "8b294db9045d6e5f94647f4c1eec1af4da143a75053c399611444b378ff966ac",
            ),
        ]
        .into_iter()
        .map(|(path, size_bytes, sha256)| ModelFile {
            path: path.into(),
            url: format!("https://huggingface.co/{repository}/resolve/{revision}/{path}"),
            size_bytes,
            sha256: Some(sha256.into()),
        })
        .collect();
        add(
            LocalAsrRuntime::SherpaOnnx,
            SHERPA_ZIPFORMER_ZH_14M_ID,
            repository,
            None,
            "Zipformer 14M Streaming (zh)",
            "zipformer",
            "online",
            &["zh"],
            ModelFileSelector::Pinned(files),
        );
        // Locally reproducible derivative; no public weight release is asserted.
        // Install via seed_bundled_model after scripts/models/paraformer-int4/build.sh.
        add(
            LocalAsrRuntime::SherpaOnnx,
            "paraformer-zh-en-small-int4-b64",
            "openless-local/paraformer-zh-en-small-int4-b64",
            None,
            "Paraformer INT4 b64 (zh/en, 43.16 MB)",
            "paraformer",
            "offline",
            &["zh", "en"],
            ModelFileSelector::Pinned(
                [
                    (
                        "model.int4-b64.onnx",
                        43_161_497,
                        "6236d6b3e7a45fa11f6c5e920ef2b869d8e2b4eab0e1f0d2fe408d95baaf0660",
                    ),
                    (
                        "tokens.txt",
                        75_352,
                        "4b2d964e18b9cf139b473003b6698fb2ed9a2a5ec55b93daa677b28f578897aa",
                    ),
                ]
                .into_iter()
                .map(|(path, size_bytes, sha256)| ModelFile {
                    path: path.into(),
                    url: format!("bundle:{path}"),
                    size_bytes,
                    sha256: Some(sha256.into()),
                })
                .collect(),
            ),
        );
        entries.extend(crate::experimental_asr::catalog_entries());
        Self { entries }
    }

    pub fn entries(&self) -> &[ModelCatalogEntry] {
        &self.entries
    }

    pub fn find(&self, runtime: LocalAsrRuntime, model_id: &str) -> Option<&ModelCatalogEntry> {
        self.entries
            .iter()
            .find(|entry| entry.target.runtime == runtime && entry.target.model_id() == model_id)
    }
}

impl Default for ModelCatalogEntry {
    fn default() -> Self {
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b")
            .expect("built-in model id");
        Self {
            target,
            repository: "Qwen/Qwen3-ASR-0.6B".into(),
            modelscope_repository: Some("Qwen/Qwen3-ASR-0.6B".into()),
            display_name: "qwen3-asr-0.6b".into(),
            family: "qwen3".into(),
            mode: "offline".into(),
            languages: vec!["multi".into()],
            selector: ModelFileSelector::QwenRepository,
        }
    }
}

fn exact(files: &[(&str, &str)]) -> ModelFileSelector {
    ModelFileSelector::Exact(
        files
            .iter()
            .map(|(remote_path, local_path)| ModelFileMapping {
                remote_path: (*remote_path).into(),
                local_path: (*local_path).into(),
            })
            .collect(),
    )
}

fn entry_is_complete(entry: &ModelCatalogEntry, directory: &Path) -> bool {
    if !crate::fs_ops::is_file(directory.join(MODEL_READY_SENTINEL)) {
        return false;
    }
    match &entry.selector {
        ModelFileSelector::Pinned(files) => files
            .iter()
            .all(|file| file.has_expected_size(&directory.join(&file.path))),
        ModelFileSelector::QwenRepository => true,
        ModelFileSelector::Exact(files) => files
            .iter()
            .all(|file| crate::fs_ops::is_file(directory.join(&file.local_path))),
        ModelFileSelector::Archive { required_paths, .. } => required_paths
            .iter()
            .all(|path| archive_required_path_is_complete(directory, path)),
        ModelFileSelector::Native => false,
    }
}

impl ModelFile {
    fn has_expected_size(&self, path: &Path) -> bool {
        crate::fs_ops::metadata(path).is_ok_and(|m| m.is_file() && m.len() == self.size_bytes)
    }

    fn matches_checksum(&self, path: &Path) -> Result<bool, BackendError> {
        match &self.sha256 {
            Some(expected) => Ok(sha256_file(path)?.eq_ignore_ascii_case(expected)),
            None => Ok(true),
        }
    }
}

fn pinned_file_url(file: &ModelFile, mirror: LocalAsrMirror) -> String {
    if mirror == LocalAsrMirror::HfMirror {
        if let Some(path) = file.url.strip_prefix("https://huggingface.co/") {
            return format!("https://hf-mirror.com/{path}");
        }
    }
    file.url.clone()
}

/// Sherpa Qwen archives use either a unified tokenizer or the legacy BPE pair.
fn archive_required_path_is_complete(directory: &Path, path: &str) -> bool {
    crate::fs_ops::is_file(directory.join(path))
        || (path == "tokenizer/tokenizer.json"
            && crate::fs_ops::is_file(directory.join("tokenizer/vocab.json"))
            && crate::fs_ops::is_file(directory.join("tokenizer/merges.txt")))
}

impl ModelManifest {
    pub fn new(
        target: LocalAsrTarget,
        repository: impl Into<String>,
        files: Vec<ModelFile>,
    ) -> Result<Self, BackendError> {
        let repository = repository.into();
        validate_model_id(target.model_id())?;
        let mut seen = BTreeSet::new();
        for file in &files {
            validate_model_path(&file.path)?;
            validate_model_url(&file.url)?;
            if !seen.insert(file.path.clone()) {
                return Err(invalid("model manifest contains duplicate files"));
            }
            if file.size_bytes > DEFAULT_MODEL_MAX_FILE_BYTES {
                return Err(invalid("model file exceeds the configured size limit"));
            }
            if let Some(sha256) = &file.sha256 {
                if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(invalid("model file has an invalid sha256"));
                }
            }
        }
        if files.is_empty() {
            return Err(invalid("model manifest must contain at least one file"));
        }
        let total_bytes = files.iter().try_fold(0u64, |total, file| {
            total
                .checked_add(file.size_bytes)
                .ok_or_else(|| invalid("model total size overflowed"))
        })?;
        Ok(Self {
            target,
            repository,
            files,
            total_bytes,
            archive: None,
        })
    }

    pub fn from_hf_pages(
        target: LocalAsrTarget,
        repository: impl Into<String>,
        pages: &[Vec<serde_json::Value>],
    ) -> Result<Self, BackendError> {
        let repository = repository.into();
        let files = merge_hf_tree_pages(&repository, target.model_id(), pages)?;
        Self::new(target, repository, files)
    }

    pub fn from_hf_pages_with_base(
        target: LocalAsrTarget,
        repository: impl Into<String>,
        pages: &[Vec<serde_json::Value>],
        base_url: &str,
    ) -> Result<Self, BackendError> {
        let repository = repository.into();
        let files = merge_hf_tree_pages_with_base(&repository, target.model_id(), pages, base_url)?;
        Self::new(target, repository, files)
    }
}

#[derive(Debug, Clone)]
pub struct ModelStoreConfig {
    pub models_root_dir: PathBuf,
    pub chunk_size_bytes: u64,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_retries: u8,
}

impl ModelStoreConfig {
    pub fn new(models_root_dir: PathBuf) -> Result<Self, BackendError> {
        if !models_root_dir.is_absolute() {
            return Err(invalid("model root directory must be absolute"));
        }
        if models_root_dir
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(invalid("model root directory cannot contain '..'"));
        }
        Ok(Self {
            models_root_dir,
            chunk_size_bytes: DEFAULT_MODEL_CHUNK_BYTES,
            max_file_bytes: DEFAULT_MODEL_MAX_FILE_BYTES,
            max_total_bytes: DEFAULT_MODEL_MAX_TOTAL_BYTES,
            max_retries: DEFAULT_MODEL_MAX_RETRIES,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelDownloadPhase {
    Started,
    Progress,
    Finished,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadProgress {
    pub runtime: LocalAsrRuntime,
    pub model_id: String,
    pub file: String,
    pub file_index: usize,
    pub file_count: usize,
    pub bytes_downloaded: u64,
    pub bytes_total: u64,
    pub phase: ModelDownloadPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub trait DownloadProgressSink: Send + Sync {
    fn publish(&self, progress: ModelDownloadProgress);
}

impl<F> DownloadProgressSink for F
where
    F: Fn(ModelDownloadProgress) + Send + Sync,
{
    fn publish(&self, progress: ModelDownloadProgress) {
        self(progress)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCacheStatus {
    pub model_id: String,
    pub ready: bool,
    pub downloaded_bytes: u64,
    pub expected_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCard {
    pub model_id: String,
    pub repository: String,
    pub downloads: u64,
    pub likes: u64,
    pub description: String,
}

pub struct ModelStore {
    config: ModelStoreConfig,
    models_root_dir: Arc<std::sync::RwLock<PathBuf>>,
    catalog: ModelCatalog,
    transport: Arc<dyn ModelTransport>,
    progress: Arc<std::sync::RwLock<Option<Arc<dyn DownloadProgressSink>>>>,
    progress_clock: Arc<Mutex<HashMap<LocalAsrTarget, u64>>>,
    verified_files: Arc<Mutex<HashMap<LocalAsrTarget, Vec<VerifiedFile>>>>,
    active_downloads: Arc<Mutex<HashMap<LocalAsrTarget, Arc<AtomicBool>>>>,
}

#[derive(PartialEq, Eq)]
struct VerifiedFile {
    path: PathBuf,
    size: u64,
    modified: std::time::SystemTime,
}

impl VerifiedFile {
    fn read(path: PathBuf, size: u64) -> Result<Self, BackendError> {
        let metadata = crate::fs_ops::symlink_metadata(&path).map_err(platform_error)?;
        if !metadata.is_file() || metadata.len() != size {
            return Err(invalid(
                "pinned model file is missing or has an unexpected size",
            ));
        }
        Ok(Self {
            path,
            size,
            modified: metadata.modified().map_err(platform_error)?,
        })
    }
}

impl ModelStore {
    pub fn new(config: ModelStoreConfig) -> Result<Self, BackendError> {
        let store = Self::with_transport(config, Arc::new(ReqwestModelTransport::new()?));
        if let Err(error) = store.finish_pending_relocation() {
            log::warn!("[model-store] deferred relocation cleanup failed: {error}");
        }
        Ok(store)
    }

    pub fn with_transport(config: ModelStoreConfig, transport: Arc<dyn ModelTransport>) -> Self {
        let models_root_dir = Arc::new(std::sync::RwLock::new(config.models_root_dir.clone()));
        Self {
            config,
            models_root_dir,
            catalog: ModelCatalog::standard(),
            transport,
            progress: Arc::new(std::sync::RwLock::new(None)),
            progress_clock: Arc::new(Mutex::new(HashMap::new())),
            verified_files: Arc::default(),
            active_downloads: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_catalog(mut self, entries: Vec<ModelCatalogEntry>) -> Self {
        self.catalog = ModelCatalog { entries };
        self
    }

    pub fn with_progress_sink(self, sink: Arc<dyn DownloadProgressSink>) -> Self {
        *self
            .progress
            .write()
            .expect("model progress sink lock poisoned") = Some(sink);
        self
    }

    pub fn set_progress_sink(&self, sink: Arc<dyn DownloadProgressSink>) {
        *self
            .progress
            .write()
            .expect("model progress sink lock poisoned") = Some(sink);
    }

    pub fn config(&self) -> &ModelStoreConfig {
        &self.config
    }

    pub fn catalog(&self) -> &ModelCatalog {
        &self.catalog
    }

    pub fn models_root_dir(&self) -> PathBuf {
        self.models_root_dir
            .read()
            .expect("model root lock poisoned")
            .clone()
    }

    pub fn list_models(
        &self,
        runtime: LocalAsrRuntime,
    ) -> Result<Vec<LocalAsrModel>, BackendError> {
        self.catalog
            .entries()
            .iter()
            .filter(|entry| entry.target.runtime == runtime)
            .map(|entry| {
                let runtime_directory = self.runtime_model_dir(&entry.target)?;
                let native = matches!(entry.selector, ModelFileSelector::Native);
                Ok(LocalAsrModel {
                    target: entry.target.clone(),
                    display_name: entry.display_name.clone(),
                    family: entry.family.clone(),
                    mode: Some(entry.mode.clone()),
                    repository: (!entry.repository.is_empty()).then(|| entry.repository.clone()),
                    languages: entry.languages.clone(),
                    installed: !native && self.is_installed(&entry.target)?,
                    downloaded_bytes: if native {
                        0
                    } else {
                        directory_size(&runtime_directory)
                            .unwrap_or(0)
                            .saturating_add(self.partial_downloaded_bytes(&entry.target, None)?)
                    },
                    size_bytes: match &entry.selector {
                        ModelFileSelector::Pinned(files) => {
                            Some(files.iter().map(|file| file.size_bytes).sum())
                        }
                        _ => None,
                    },
                })
            })
            .collect()
    }

    pub async fn remote_info(
        &self,
        target: LocalAsrTarget,
        mirror: crate::local_asr_catalog::LocalAsrMirror,
    ) -> Result<LocalAsrRemoteInfo, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        let files = match &entry.selector {
            ModelFileSelector::Pinned(files) => files
                .iter()
                .map(|file| LocalAsrRemoteFile {
                    path: pinned_file_url(file, mirror),
                    local_path: Some(file.path.clone()),
                    size_bytes: file.size_bytes,
                    sha256: file.sha256.clone(),
                })
                .collect(),
            ModelFileSelector::Native => {
                return Err(BackendError::new(
                    BackendErrorCode::Unsupported,
                    "native runtime manages this model install",
                ));
            }
            ModelFileSelector::Archive {
                url,
                size_bytes,
                sha256,
                ..
            } => vec![LocalAsrRemoteFile {
                path: url.clone(),
                local_path: archive_file_name(url),
                size_bytes: *size_bytes,
                sha256: Some(sha256.clone()),
            }],
            ModelFileSelector::QwenRepository | ModelFileSelector::Exact(_) => self
                .fetch_remote_manifest(target.clone(), entry, mirror, None)
                .await?
                .files
                .into_iter()
                .map(|file| LocalAsrRemoteFile {
                    path: file.url,
                    local_path: Some(file.path),
                    size_bytes: file.size_bytes,
                    sha256: file.sha256,
                })
                .collect(),
        };
        Ok(LocalAsrRemoteInfo {
            target,
            mirror,
            total_bytes: files.iter().map(|file| file.size_bytes).sum(),
            files,
        })
    }

    pub async fn model_card(
        &self,
        target: LocalAsrTarget,
        mirror: crate::local_asr_catalog::LocalAsrMirror,
    ) -> Result<LocalAsrModelCard, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        if matches!(entry.selector, ModelFileSelector::Native) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "native runtime manages this model card",
            ));
        }
        let card = if entry.repository.is_empty() {
            ModelCard {
                model_id: target.model_id().into(),
                repository: String::new(),
                downloads: 0,
                likes: 0,
                description: entry.display_name.clone(),
            }
        } else if mirror == crate::local_asr_catalog::LocalAsrMirror::Modelscope {
            self.fetch_modelscope_model_card(target.model_id(), modelscope_repository(entry)?)
                .await?
        } else {
            self.fetch_hf_model_card(
                target.model_id(),
                &entry.repository,
                model_mirror_base(mirror)?,
            )
            .await?
        };
        Ok(LocalAsrModelCard {
            target,
            mirror,
            downloads: card.downloads,
            likes: card.likes,
            description: card.description,
        })
    }

    pub async fn download_target(
        &self,
        target: LocalAsrTarget,
        mirror: crate::local_asr_catalog::LocalAsrMirror,
    ) -> Result<ModelCacheStatus, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .cloned()
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        if matches!(entry.selector, ModelFileSelector::Native) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "native runtime manages this model install",
            ));
        }
        if matches!(&entry.selector, ModelFileSelector::Pinned(files) if files.iter().any(|f| f.url.starts_with("bundle:")))
        {
            return Err(BackendError::new(BackendErrorCode::Unsupported,
                "build the Paraformer bundle with scripts/models/paraformer-int4/build.sh and install with seed_bundled_model"));
        }
        let (cancelled, _active_guard) = self.begin_active_download(&target)?;
        let manifest = match entry.selector.clone() {
            ModelFileSelector::Pinned(mut files) => {
                for file in &mut files {
                    file.url = pinned_file_url(file, mirror);
                }
                ModelManifest::new(target.clone(), &entry.repository, files)
            }
            ModelFileSelector::Native => unreachable!("native selector returned above"),
            ModelFileSelector::Archive {
                url,
                root_dir,
                size_bytes,
                sha256,
                required_paths,
            } => archive_file_name(&url)
                .ok_or_else(|| invalid("archive URL has no file name"))
                .and_then(|file_path| {
                    let mut manifest = ModelManifest::new(
                        target.clone(),
                        "github-release",
                        vec![ModelFile {
                            path: file_path.clone(),
                            url,
                            size_bytes,
                            sha256: Some(sha256),
                        }],
                    )?;
                    manifest.archive = Some(ModelArchiveSpec {
                        file_path,
                        root_dir,
                        required_paths,
                    });
                    Ok(manifest)
                }),
            ModelFileSelector::QwenRepository | ModelFileSelector::Exact(_) => {
                self.fetch_remote_manifest(
                    target.clone(),
                    &entry,
                    mirror,
                    Some(Arc::clone(&cancelled)),
                )
                .await
            }
        };
        let manifest = match manifest {
            Ok(manifest) => manifest,
            Err(error) => {
                self.emit_target_terminal(
                    &target,
                    if error.code == BackendErrorCode::Cancelled {
                        ModelDownloadPhase::Cancelled
                    } else {
                        ModelDownloadPhase::Failed
                    },
                    error.message.clone(),
                );
                return Err(error);
            }
        };
        self.download_registered(manifest, cancelled).await
    }

    async fn fetch_remote_manifest(
        &self,
        target: LocalAsrTarget,
        entry: &ModelCatalogEntry,
        mirror: crate::local_asr_catalog::LocalAsrMirror,
        cancelled: Option<Arc<AtomicBool>>,
    ) -> Result<ModelManifest, BackendError> {
        if mirror == crate::local_asr_catalog::LocalAsrMirror::Modelscope {
            self.fetch_modelscope_manifest_with_cancel(
                target,
                modelscope_repository(entry)?,
                cancelled,
            )
            .await
        } else {
            self.fetch_hf_manifest_with_cancel(
                target,
                &entry.repository,
                model_mirror_base(mirror)?,
                cancelled,
            )
            .await
        }
    }

    async fn fetch_modelscope_manifest_with_cancel(
        &self,
        target: LocalAsrTarget,
        repository: &str,
        cancelled: Option<Arc<AtomicBool>>,
    ) -> Result<ModelManifest, BackendError> {
        validate_model_id(target.model_id())?;
        validate_repository(repository)?;
        let entry = self
            .catalog
            .entries()
            .iter()
            .find(|entry| {
                entry.target == target && entry.modelscope_repository.as_deref() == Some(repository)
            })
            .ok_or_else(|| invalid("model is not present in the ModelScope catalog"))?;
        if matches!(
            entry.selector,
            ModelFileSelector::Native | ModelFileSelector::Archive { .. }
        ) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "selected model is not downloaded from a ModelScope repository",
            ));
        }
        let request = self.transport.request(ModelTransportRequest {
            url: format!(
                "{MODELSCOPE_BASE_URL}/api/v1/models/{repository}/repo/files?Revision=master&Recursive=True"
            ),
            range: None,
            max_response_bytes: DEFAULT_MODEL_METADATA_BYTES,
        });
        let response = if let Some(cancelled) = cancelled {
            tokio::select! {
                value = request => value?,
                () = wait_until_cancelled(cancelled) => return Err(cancelled_error()),
            }
        } else {
            request.await?
        };
        if response.status != 200 {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!(
                    "ModelScope manifest request returned HTTP {}",
                    response.status
                ),
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&response.bytes)
            .map_err(|error| invalid(format!("invalid ModelScope manifest JSON: {error}")))?;
        if value.get("Success").and_then(serde_json::Value::as_bool) != Some(true) {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                value
                    .get("Message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("ModelScope manifest request failed"),
            ));
        }
        let files = value
            .pointer("/Data/Files")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| invalid("ModelScope manifest response is missing files"))?;
        let files = parse_modelscope_files(entry, repository, files)?;
        let manifest = ModelManifest::new(target, repository, files)?;
        if manifest.total_bytes > self.config.max_total_bytes {
            return Err(invalid("model exceeds the configured total size limit"));
        }
        Ok(manifest)
    }

    pub async fn fetch_hf_manifest(
        &self,
        target: LocalAsrTarget,
        repository: &str,
        base_url: &str,
    ) -> Result<ModelManifest, BackendError> {
        self.fetch_hf_manifest_with_cancel(target, repository, base_url, None)
            .await
    }

    async fn fetch_hf_manifest_with_cancel(
        &self,
        target: LocalAsrTarget,
        repository: &str,
        base_url: &str,
        cancelled: Option<Arc<AtomicBool>>,
    ) -> Result<ModelManifest, BackendError> {
        validate_model_id(target.model_id())?;
        let base_url = base_url.trim_end_matches('/');
        validate_model_url(&format!("{base_url}/"))?;
        let entry = self
            .catalog
            .entries()
            .iter()
            .find(|entry| entry.target == target && entry.repository == repository)
            .ok_or_else(|| invalid("model is not present in the Core catalog"))?;
        if matches!(
            entry.selector,
            ModelFileSelector::Native | ModelFileSelector::Archive { .. }
        ) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "selected model is not downloaded from a Hugging Face tree",
            ));
        }
        let mut pages = Vec::new();
        let mut url = format!("{base_url}/api/models/{repository}/tree/main?limit=1000");
        let mut seen_urls = BTreeSet::new();
        for page_index in 0..100 {
            if !seen_urls.insert(url.clone()) {
                return Err(invalid("model manifest pagination repeated a URL"));
            }
            let request = self.transport.request(ModelTransportRequest {
                url: url.clone(),
                range: None,
                max_response_bytes: DEFAULT_MODEL_METADATA_BYTES,
            });
            let response = if let Some(cancelled) = cancelled.as_ref() {
                tokio::select! {
                    value = request => value?,
                    () = wait_until_cancelled(Arc::clone(cancelled)) => {
                        return Err(cancelled_error());
                    }
                }
            } else {
                request.await?
            };
            if response.status != 200 {
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    format!("model manifest request returned HTTP {}", response.status),
                ));
            }
            let value: serde_json::Value = serde_json::from_slice(&response.bytes)
                .map_err(|error| invalid(format!("invalid model manifest JSON: {error}")))?;
            let entries = value
                .as_array()
                .cloned()
                .or_else(|| {
                    value
                        .get("entries")
                        .and_then(|items| items.as_array())
                        .cloned()
                })
                .ok_or_else(|| invalid("model manifest response must be an array"))?;
            pages.push(entries);
            let next = match response.metadata.link.as_deref() {
                Some(link) => next_hf_link(link, &url, base_url)?,
                None => None,
            };
            let Some(next) = next else {
                break;
            };
            if page_index == 99 {
                return Err(invalid("model manifest pagination exceeded the page limit"));
            }
            url = next;
        }
        manifest_from_hf_pages(entry, &pages, base_url, self.config.max_total_bytes)
    }

    async fn fetch_modelscope_model_card(
        &self,
        model_id: &str,
        repository: &str,
    ) -> Result<ModelCard, BackendError> {
        validate_model_id(model_id)?;
        validate_repository(repository)?;
        let response = self
            .transport
            .request(ModelTransportRequest {
                url: format!("{MODELSCOPE_BASE_URL}/openapi/v1/models/{repository}"),
                range: None,
                max_response_bytes: DEFAULT_MODEL_METADATA_BYTES,
            })
            .await?;
        if response.status != 200 {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!(
                    "ModelScope model card request returned HTTP {}",
                    response.status
                ),
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&response.bytes)
            .map_err(|error| invalid(format!("invalid ModelScope model card JSON: {error}")))?;
        if value.get("success").and_then(serde_json::Value::as_bool) != Some(true) {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                "ModelScope model card request failed",
            ));
        }
        let data = value
            .get("data")
            .ok_or_else(|| invalid("ModelScope model card response is missing data"))?;
        let description = data
            .get("description")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| data.get("readme").and_then(serde_json::Value::as_str))
            .map(first_readme_paragraph)
            .unwrap_or_default();
        Ok(ModelCard {
            model_id: model_id.into(),
            repository: repository.into(),
            downloads: data
                .get("downloads")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            likes: data
                .get("likes")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            description: truncate_description(&description),
        })
    }

    pub async fn fetch_hf_model_card(
        &self,
        model_id: &str,
        repository: &str,
        base_url: &str,
    ) -> Result<ModelCard, BackendError> {
        validate_model_id(model_id)?;
        let base_url = base_url.trim_end_matches('/');
        validate_model_url(&format!("{base_url}/"))?;
        let response = self
            .transport
            .request(ModelTransportRequest {
                url: format!("{base_url}/api/models/{repository}"),
                range: None,
                max_response_bytes: DEFAULT_MODEL_METADATA_BYTES,
            })
            .await?;
        if response.status != 200 {
            return Err(BackendError::new(
                BackendErrorCode::Provider,
                format!("model card request returned HTTP {}", response.status),
            ));
        }
        let value: serde_json::Value = serde_json::from_slice(&response.bytes)
            .map_err(|error| invalid(format!("invalid model card JSON: {error}")))?;
        let mut description = value
            .pointer("/cardData/summary")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                value
                    .get("description")
                    .and_then(|value| value.as_str())
                    .filter(|value| !value.trim().is_empty())
            })
            .unwrap_or_default()
            .to_string();
        if description.trim().is_empty() {
            let readme = self
                .transport
                .request(ModelTransportRequest {
                    url: format!("{base_url}/{repository}/raw/main/README.md"),
                    range: None,
                    max_response_bytes: DEFAULT_MODEL_METADATA_BYTES,
                })
                .await;
            if let Ok(response) = readme {
                if response.status == 200 {
                    description = std::str::from_utf8(&response.bytes)
                        .map(first_readme_paragraph)
                        .unwrap_or_default();
                }
            }
        }
        Ok(ModelCard {
            model_id: model_id.into(),
            repository: repository.into(),
            downloads: value
                .get("downloads")
                .and_then(|value| value.as_u64())
                .unwrap_or(0),
            likes: value
                .get("likes")
                .and_then(|value| value.as_u64())
                .unwrap_or(0),
            description: truncate_description(&description),
        })
    }

    pub fn model_dir(&self, target: &LocalAsrTarget) -> Result<PathBuf, BackendError> {
        validate_model_id(target.model_id())?;
        let root = self.models_root_dir();
        Ok(match target.runtime {
            LocalAsrRuntime::Generic => root.join(target.model_id()),
            LocalAsrRuntime::Foundry => root.join("foundry-local"),
            LocalAsrRuntime::SherpaOnnx => root.join("sherpa-onnx").join(target.model_id()),
        })
    }

    pub fn is_native(&self, target: &LocalAsrTarget) -> Result<bool, BackendError> {
        self.catalog
            .find(target.runtime, target.model_id())
            .map(|entry| matches!(entry.selector, ModelFileSelector::Native))
            .ok_or_else(|| invalid("unknown local ASR model"))
    }

    pub fn is_installed(&self, target: &LocalAsrTarget) -> Result<bool, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        if matches!(entry.selector, ModelFileSelector::Native) {
            return Ok(false);
        }
        if entry_is_complete(entry, &self.model_dir(target)?) {
            return Ok(true);
        }
        if target.runtime == LocalAsrRuntime::Generic
            && target.model_id() == "whisper-large-v3-turbo"
        {
            let q5 = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-large-v3-turbo-q5")?;
            let q5_entry = self
                .catalog
                .find(q5.runtime, q5.model_id())
                .expect("built-in Q5 model");
            return Ok(entry_is_complete(q5_entry, &self.model_dir(&q5)?));
        }
        Ok(false)
    }

    /// Only Sherpa is guaranteed by supports_sherpa_fallback. Probe in priority
    /// order, without downloading or loading weights on the capture path.
    pub(crate) fn installed_sherpa_fallback(&self, selected: &str) -> Option<&str> {
        let runtime = LocalAsrRuntime::SherpaOnnx;
        let preferred = [
            "paraformer-zh-en-small-int4-b64",
            crate::local_asr_catalog::SHERPA_ZIPFORMER_ZH_14M_ID,
            selected.trim(),
        ];
        preferred
            .iter()
            .filter_map(|id| self.catalog.find(runtime, id))
            .chain(self.catalog.entries().iter().filter(|entry| {
                entry.target.runtime == runtime && !preferred.contains(&entry.target.model_id())
            }))
            .find(|entry| self.is_installed(&entry.target).unwrap_or(false))
            .map(|entry| entry.target.model_id())
    }

    pub fn runtime_model_dir(&self, target: &LocalAsrTarget) -> Result<PathBuf, BackendError> {
        let primary = self.model_dir(target)?;
        if target.runtime == LocalAsrRuntime::Generic
            && target.model_id() == "whisper-large-v3-turbo"
            && !entry_is_complete(
                self.catalog
                    .find(target.runtime, target.model_id())
                    .expect("built-in Turbo model"),
                &primary,
            )
        {
            let q5 = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-large-v3-turbo-q5")?;
            let fallback = self.model_dir(&q5)?;
            if self.is_installed(&q5)? {
                return Ok(fallback);
            }
        }
        Ok(primary)
    }

    /// Resolve a pinned installation on a preparation worker. Unchanged files
    /// reuse successful verification for the lifetime of this store.
    pub fn verified_pinned_model_dir(
        &self,
        target: &LocalAsrTarget,
    ) -> Result<PathBuf, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        let ModelFileSelector::Pinned(files) = &entry.selector else {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "model does not use pinned files",
            ));
        };
        let directory = self.model_dir(target)?;
        if !crate::fs_ops::is_file(directory.join(MODEL_READY_SENTINEL)) {
            return Err(invalid("pinned model installation is incomplete"));
        }
        self.verify_pinned_files(target, &directory, files)?;
        Ok(directory)
    }

    fn verify_pinned_files(
        &self,
        target: &LocalAsrTarget,
        directory: &Path,
        files: &[ModelFile],
    ) -> Result<(), BackendError> {
        let mut cache = self
            .verified_files
            .lock()
            .expect("model verification lock poisoned");
        let verified = cache.entry(target.clone()).or_default();
        verified.retain(|stamp| stamp.path.starts_with(directory));
        for file in files {
            let path = directory.join(&file.path);
            let stamp = VerifiedFile::read(path.clone(), file.size_bytes);
            if stamp.as_ref().is_ok_and(|stamp| verified.contains(stamp)) {
                continue;
            }
            verified.retain(|old| old.path != path);
            let stamp = stamp?;
            if file.sha256.is_none() || !file.matches_checksum(&path)? {
                return Err(invalid(format!("checksum mismatch for {}", file.path)));
            }
            if VerifiedFile::read(path, file.size_bytes)? != stamp {
                return Err(invalid("pinned model file changed during verification"));
            }
            verified.push(stamp);
        }
        Ok(())
    }

    /// Register a trusted, unpacked mobile bundle in the normal Sherpa channel.
    /// Only catalog-pinned files are copied; callers should use a startup worker.
    /// Desktop hosts continue to use on-demand downloads.
    pub fn seed_bundled_model(
        &self,
        model_id: &str,
        source_dir: &Path,
    ) -> Result<PathBuf, BackendError> {
        let target = LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, model_id)?;
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        let ModelFileSelector::Pinned(files) = &entry.selector else {
            return Err(invalid("bundled models require catalog-pinned files"));
        };
        let (cancelled, _active) = self.begin_active_download(&target)?;
        let check_cancelled = || {
            if cancelled.load(Ordering::Acquire) {
                Err(cancelled_error())
            } else {
                Ok(())
            }
        };
        let destination = self.model_dir(&target)?;
        if self
            .verify_pinned_files(&target, &destination, files)
            .is_ok()
        {
            check_cancelled()?;
            let marker = destination.join(MODEL_READY_SENTINEL);
            if !crate::fs_ops::symlink_metadata(&marker).is_ok_and(|m| m.is_file()) {
                let temporary = destination.join(format!(".bundle-ready-{}", uuid::Uuid::new_v4()));
                crate::fs_ops::atomic_write(&temporary, &marker, b"ready\n")
                    .map_err(platform_error)?;
            }
            return Ok(destination);
        }
        let stage = destination.with_file_name(format!(".bundle-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&stage).map_err(platform_error)?;
        let result = (|| {
            for file in files {
                check_cancelled()?;
                let source = source_dir.join(&file.path);
                VerifiedFile::read(source.clone(), file.size_bytes)?;
                let output = stage.join(&file.path);
                crate::fs_ops::create_dir_all(output.parent().expect("staged file parent"))
                    .map_err(platform_error)?;
                crate::fs_ops::copy(source, output).map_err(platform_error)?;
            }
            self.verify_pinned_files(&target, &stage, files)?;
            crate::fs_ops::write(stage.join(MODEL_READY_SENTINEL), b"ready\n")
                .map_err(platform_error)?;
            check_cancelled()?;
            commit_staging(&stage, &destination)?;
            // Rename preserves file metadata; transfer the verified stamps rather
            // than reading gigabytes again at the first recognizer preparation.
            let mut cache = self
                .verified_files
                .lock()
                .expect("model verification lock poisoned");
            if let Some(stamps) = cache.get_mut(&target) {
                for stamp in stamps {
                    if let Ok(relative) = stamp.path.strip_prefix(&stage) {
                        stamp.path = destination.join(relative);
                    }
                }
            }
            Ok(destination)
        })();
        if result.is_err() {
            let _ = crate::fs_ops::remove_dir_all(&stage);
        }
        result
    }

    /// File-only status for opt-in pinned packages. Runtime caches, Python
    /// environments and licenses are not model-download progress.
    pub fn pinned_model_status(
        &self,
        target: &LocalAsrTarget,
    ) -> Result<ModelCacheStatus, BackendError> {
        let entry = self
            .catalog
            .find(target.runtime, target.model_id())
            .ok_or_else(|| invalid("unknown local ASR model"))?;
        let ModelFileSelector::Pinned(files) = &entry.selector else {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "model does not use pinned files",
            ));
        };
        let manifest = ModelManifest::new(target.clone(), entry.repository.clone(), files.clone())?;
        self.status(&manifest)
    }

    pub fn status(&self, manifest: &ModelManifest) -> Result<ModelCacheStatus, BackendError> {
        let dir = self.model_dir(&manifest.target)?;
        let complete_bytes = manifest
            .files
            .iter()
            .map(|file| {
                crate::fs_ops::metadata(dir.join(&file.path))
                    .map(|meta| meta.len())
                    .unwrap_or(0)
            })
            .fold(0u64, u64::saturating_add);
        let expected = manifest
            .files
            .iter()
            .map(|file| (file.path.clone(), file.size_bytes))
            .collect();
        let downloaded_bytes = complete_bytes
            .saturating_add(self.partial_downloaded_bytes(&manifest.target, Some(&expected))?);
        let complete_files = manifest
            .files
            .iter()
            .all(|file| file.has_expected_size(&dir.join(&file.path)));
        Ok(ModelCacheStatus {
            model_id: manifest.target.model_id().to_string(),
            ready: crate::fs_ops::is_file(dir.join(MODEL_READY_SENTINEL)) && complete_files,
            downloaded_bytes,
            expected_bytes: manifest.total_bytes,
        })
    }

    fn partial_downloaded_bytes(
        &self,
        target: &LocalAsrTarget,
        expected: Option<&BTreeMap<String, u64>>,
    ) -> Result<u64, BackendError> {
        let staging = self.models_root_dir().join(staging_dir_name(target));
        if !crate::fs_ops::is_dir(&staging)
            || !crate::fs_ops::is_file(staging.join(MODEL_PARTIAL_INDEX))
        {
            return Ok(0);
        }
        match trusted_partial_bytes(
            &staging,
            expected,
            self.config.max_file_bytes,
            self.config.max_total_bytes,
        )? {
            Some(bytes) => Ok(bytes),
            None => {
                let active = self
                    .active_downloads
                    .lock()
                    .expect("model download lock poisoned");
                if !active.contains_key(target) {
                    crate::fs_ops::remove_dir_all(staging).map_err(platform_error)?;
                }
                Ok(0)
            }
        }
    }

    pub async fn download(
        &self,
        manifest: ModelManifest,
    ) -> Result<ModelCacheStatus, BackendError> {
        if self.is_native(&manifest.target).unwrap_or(false) {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "native models are installed by the runtime adapter",
            ));
        }
        let (cancelled, _active_guard) = self.begin_active_download(&manifest.target)?;
        self.download_registered(manifest, cancelled).await
    }

    fn begin_active_download(
        &self,
        target: &LocalAsrTarget,
    ) -> Result<(Arc<AtomicBool>, ActiveDownloadGuard), BackendError> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut active = self
            .active_downloads
            .lock()
            .expect("model download lock poisoned");
        if active.contains_key(target) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "model download is already in progress",
            ));
        }
        active.insert(target.clone(), Arc::clone(&cancelled));
        Ok((
            Arc::clone(&cancelled),
            ActiveDownloadGuard {
                active: Arc::clone(&self.active_downloads),
                target: target.clone(),
                cancelled,
            },
        ))
    }

    async fn download_registered(
        &self,
        manifest: ModelManifest,
        cancelled: Arc<AtomicBool>,
    ) -> Result<ModelCacheStatus, BackendError> {
        let progress_manifest = manifest.clone();
        let result = self.download_with_manifest(manifest, cancelled).await;
        if let Err(error) = &result {
            if error.code != BackendErrorCode::Busy {
                self.emit(
                    &progress_manifest,
                    "",
                    progress_manifest.files.len(),
                    if error.code == BackendErrorCode::Cancelled {
                        ModelDownloadPhase::Cancelled
                    } else {
                        ModelDownloadPhase::Failed
                    },
                    None,
                    Some(error.message.clone()),
                );
            }
        }
        result
    }

    async fn download_with_manifest(
        &self,
        manifest: ModelManifest,
        cancelled: Arc<AtomicBool>,
    ) -> Result<ModelCacheStatus, BackendError> {
        if manifest.total_bytes > self.config.max_total_bytes {
            return Err(invalid("model exceeds the configured total size limit"));
        }
        if manifest
            .files
            .iter()
            .any(|file| file.size_bytes > self.config.max_file_bytes)
        {
            return Err(invalid("model file exceeds the configured size limit"));
        }
        let root = self.models_root_dir();
        crate::fs_ops::create_dir_all(&root).map_err(platform_error)?;
        let staging = root.join(staging_dir_name(&manifest.target));
        crate::fs_ops::create_dir_all(&staging).map_err(platform_error)?;
        let mut partial = restore_partial_index(&staging, &manifest)?;
        self.emit(&manifest, "", 0, ModelDownloadPhase::Started, None, None);
        let mut downloaded_before: u64 = partial.files.values().copied().sum();
        for (file_index, file) in manifest.files.iter().enumerate() {
            if cancelled.load(Ordering::Acquire) {
                return Err(cancelled_error());
            }
            let path = staging.join(&file.path);
            validate_model_path(&file.path)?;
            if let Some(parent) = path.parent() {
                crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
            }
            let mut offset = partial.files.get(&file.path).copied().unwrap_or(0);
            let mut output = crate::fs_ops::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(offset == 0)
                .open(&path)
                .map_err(platform_error)?;
            if offset > 0 {
                output
                    .seek(std::io::SeekFrom::Start(offset))
                    .map_err(platform_error)?;
            }
            while offset < file.size_bytes {
                if cancelled.load(Ordering::Acquire) {
                    return Err(cancelled_error());
                }
                // Optional packages use smaller resumable ranges: large MLX/Core ML
                // objects must not repeatedly restart a 32 MiB body on slow links.
                // Existing Windows/native and legacy transfers retain their settings.
                let chunk_bytes =
                    model_download_chunk_bytes(&manifest.target, self.config.chunk_size_bytes);
                let end = (offset + chunk_bytes).min(file.size_bytes) - 1;
                let mut response = None;
                let mut last_error = None;
                for attempt in 0..=self.config.max_retries {
                    let request = self.transport.request(ModelTransportRequest {
                        url: file.url.clone(),
                        range: Some((offset, end)),
                        max_response_bytes: end - offset + 1,
                    });
                    let requested = tokio::select! {
                        value = request => value,
                        () = wait_until_cancelled(Arc::clone(&cancelled)) => {
                            return Err(cancelled_error());
                        }
                    };
                    match requested {
                        Ok(value) => {
                            match validate_range_response(&value, offset, end, file.size_bytes) {
                                Ok(()) => {
                                    response = Some(value);
                                    break;
                                }
                                Err(error) => last_error = Some(error.message),
                            }
                        }
                        Err(error) => last_error = Some(error.message),
                    }
                    if attempt < self.config.max_retries {
                        tokio::time::sleep(Duration::from_millis(
                            50u64.saturating_mul(1u64 << attempt.min(6)),
                        ))
                        .await;
                    }
                }
                let response = match response {
                    Some(response) => response,
                    None => {
                        let message = last_error.unwrap_or_else(|| "model download failed".into());
                        return Err(
                            BackendError::new(BackendErrorCode::Provider, message).retryable(true)
                        );
                    }
                };
                if cancelled.load(Ordering::Acquire) {
                    return Err(cancelled_error());
                }
                output.write_all(&response.bytes).map_err(platform_error)?;
                let received = response.bytes.len() as u64;
                offset = offset.saturating_add(received);
                downloaded_before = downloaded_before.saturating_add(received);
                partial.files.insert(file.path.clone(), offset);
                write_partial_index(&staging, &partial)?;
                self.emit(
                    &manifest,
                    &file.path,
                    file_index,
                    ModelDownloadPhase::Progress,
                    Some((downloaded_before, manifest.total_bytes)),
                    None,
                );
            }
            output.flush().map_err(platform_error)?;
            if !file.matches_checksum(&path)? {
                let _ = crate::fs_ops::remove_file(&path);
                return Err(BackendError::new(
                    BackendErrorCode::Provider,
                    format!("checksum mismatch for {}", file.path),
                ));
            }
            partial.files.insert(file.path.clone(), file.size_bytes);
            write_partial_index(&staging, &partial)?;
        }
        if let Some(archive) = &manifest.archive {
            expand_tar_bz2_archive(
                &staging,
                archive,
                self.config.max_file_bytes,
                self.config.max_total_bytes,
            )?;
        }
        let sentinel = staging.join(MODEL_READY_SENTINEL);
        crate::fs_ops::write(&sentinel, b"ready\n").map_err(platform_error)?;
        let _ = crate::fs_ops::remove_file(staging.join(MODEL_PARTIAL_INDEX));
        let destination = self.model_dir(&manifest.target)?;
        commit_staging(&staging, &destination)?;
        self.emit(
            &manifest,
            "",
            manifest.files.len(),
            ModelDownloadPhase::Finished,
            Some((manifest.total_bytes, manifest.total_bytes)),
            None,
        );
        if manifest.archive.is_some() {
            Ok(ModelCacheStatus {
                model_id: manifest.target.model_id().to_string(),
                ready: crate::fs_ops::is_file(destination.join(MODEL_READY_SENTINEL)),
                downloaded_bytes: manifest.total_bytes,
                expected_bytes: manifest.total_bytes,
            })
        } else {
            self.status(&manifest)
        }
    }

    pub fn cancel_download(&self, target: &LocalAsrTarget) -> Result<bool, BackendError> {
        validate_model_id(target.model_id())?;
        let active = self
            .active_downloads
            .lock()
            .expect("model download lock poisoned")
            .get(target)
            .cloned();
        if let Some(cancelled) = active {
            cancelled.store(true, Ordering::Release);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub async fn cancel_all_downloads_and_wait(&self) -> Result<(), BackendError> {
        {
            let active = self
                .active_downloads
                .lock()
                .expect("model download lock poisoned");
            for cancelled in active.values() {
                cancelled.store(true, Ordering::Release);
            }
        }
        for _ in 0..3_000 {
            if self
                .active_downloads
                .lock()
                .expect("model download lock poisoned")
                .is_empty()
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Err(BackendError::new(
            BackendErrorCode::Busy,
            "timed out while waiting for model downloads to stop",
        ))
    }

    fn emit(
        &self,
        manifest: &ModelManifest,
        file: &str,
        file_index: usize,
        phase: ModelDownloadPhase,
        bytes: Option<(u64, u64)>,
        error: Option<String>,
    ) {
        let sink = self
            .progress
            .read()
            .expect("model progress sink lock poisoned")
            .clone();
        let Some(sink) = sink else {
            return;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_millis() as u64)
            .unwrap_or(0);
        let mut clocks = self
            .progress_clock
            .lock()
            .expect("model progress lock poisoned");
        let last = clocks.entry(manifest.target.clone()).or_default();
        if phase == ModelDownloadPhase::Progress && now.saturating_sub(*last) < 150 {
            return;
        }
        *last = now;
        let (downloaded, total) = bytes.unwrap_or((0, manifest.total_bytes));
        sink.publish(ModelDownloadProgress {
            runtime: manifest.target.runtime,
            model_id: manifest.target.model_id().to_string(),
            file: file.into(),
            file_index,
            file_count: manifest.files.len(),
            bytes_downloaded: downloaded,
            bytes_total: total,
            phase,
            error,
        });
    }

    fn emit_target_terminal(
        &self,
        target: &LocalAsrTarget,
        phase: ModelDownloadPhase,
        error: String,
    ) {
        let sink = self
            .progress
            .read()
            .expect("model progress sink lock poisoned")
            .clone();
        if let Some(sink) = sink {
            sink.publish(ModelDownloadProgress {
                runtime: target.runtime,
                model_id: target.model_id().to_string(),
                file: String::new(),
                file_index: 0,
                file_count: 0,
                bytes_downloaded: 0,
                bytes_total: 0,
                phase,
                error: Some(error),
            });
        }
    }

    pub fn cleanup_incomplete(&self, target: &LocalAsrTarget) -> Result<(), BackendError> {
        validate_model_id(target.model_id())?;
        // Hold the download gate so a new transfer cannot create staging files during cleanup.
        let active = self
            .active_downloads
            .lock()
            .expect("model download lock poisoned");
        if active.contains_key(target) {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "model download is in progress",
            ));
        }
        let staging = self.models_root_dir().join(staging_dir_name(target));
        if crate::fs_ops::exists(&staging).unwrap_or(false) {
            crate::fs_ops::remove_dir_all(staging).map_err(platform_error)?;
        }
        Ok(())
    }

    pub fn migrate_legacy_root(&self, legacy_root: &Path) -> Result<(), BackendError> {
        if !legacy_root.is_absolute() {
            return Err(invalid("legacy model root must be absolute"));
        }
        if !crate::fs_ops::is_dir(legacy_root) {
            return Ok(());
        }
        let root = self.models_root_dir();
        crate::fs_ops::create_dir_all(&root).map_err(platform_error)?;
        for entry in self.catalog.entries() {
            if matches!(entry.selector, ModelFileSelector::Native) {
                continue;
            }
            let destination = self.model_dir(&entry.target)?;
            if entry.target.runtime == LocalAsrRuntime::SherpaOnnx {
                let legacy_staging =
                    legacy_root.join(format!(".{}.staging", entry.target.model_id()));
                let staging = root.join(staging_dir_name(&entry.target));
                if crate::fs_ops::is_dir(&legacy_staging) && legacy_staging != staging {
                    copy_dir_missing(&legacy_staging, &staging).map_err(platform_error)?;
                    if source_fully_copied(&legacy_staging, &staging)? {
                        remove_path(&legacy_staging)?;
                    }
                }
            }
            if entry.target.runtime == LocalAsrRuntime::Generic
                && entry.target.model_id() == "whisper-large-v3-turbo-q5"
            {
                migrate_legacy_q5(legacy_root, &destination)?;
            }
            for source in legacy_source_candidates(legacy_root, &entry.target) {
                if !crate::fs_ops::exists(&source).unwrap_or(false) || source == destination {
                    continue;
                }
                copy_legacy_entry_missing(entry, &source, &destination)?;
                migrate_ready_sentinel(&destination)?;
                mark_ready_if_complete(entry, &destination)?;
                if source_fully_copied(&source, &destination)? {
                    remove_path(&source)?;
                }
            }
            migrate_ready_sentinel(&destination)?;
            mark_ready_if_complete(entry, &destination)?;
        }
        let legacy_foundry = legacy_root.join("foundry-local");
        let foundry_destination = root.join("foundry-local");
        if crate::fs_ops::exists(&legacy_foundry).unwrap_or(false)
            && legacy_foundry != foundry_destination
        {
            copy_dir_missing(&legacy_foundry, &foundry_destination).map_err(platform_error)?;
            if source_fully_copied(&legacy_foundry, &foundry_destination)? {
                remove_path(&legacy_foundry)?;
            }
        }
        for entry in self
            .catalog
            .entries()
            .iter()
            .filter(|entry| entry.target.runtime == LocalAsrRuntime::Foundry)
        {
            remove_marker_only_directory(&root.join(entry.target.model_id()))?;
        }
        Ok(())
    }

    pub fn relocate_root(&self, next_root: PathBuf) -> Result<(), BackendError> {
        let next = ModelStoreConfig::new(next_root)?.models_root_dir;
        if !self
            .active_downloads
            .lock()
            .expect("model download lock poisoned")
            .is_empty()
        {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "model downloads are still active",
            ));
        }
        let current = self.models_root_dir();
        if current != next {
            if crate::fs_ops::is_file(current.join(MODEL_RELOCATION_JOURNAL)) {
                return Err(BackendError::new(
                    BackendErrorCode::Busy,
                    "a model relocation is waiting for restart",
                ));
            }
            if next.starts_with(&current) || current.starts_with(&next) {
                return Err(invalid("model roots cannot be nested inside one another"));
            }
            self.migrate_root_contents(&current, &next)?;
            write_relocation_journal(&next, &current)?;
            *self
                .models_root_dir
                .write()
                .expect("model root lock poisoned") = next;
        }
        Ok(())
    }

    pub fn rollback_relocation(&self, previous_root: PathBuf) -> Result<(), BackendError> {
        let current = self.models_root_dir();
        *self
            .models_root_dir
            .write()
            .expect("model root lock poisoned") = previous_root;
        let journal = current.join(MODEL_RELOCATION_JOURNAL);
        if crate::fs_ops::exists(&journal).unwrap_or(false) {
            crate::fs_ops::remove_file(journal).map_err(platform_error)?;
        }
        Ok(())
    }

    pub fn finish_pending_relocation(&self) -> Result<(), BackendError> {
        let root = self.models_root_dir();
        let journal_path = root.join(MODEL_RELOCATION_JOURNAL);
        if !crate::fs_ops::is_file(&journal_path) {
            return Ok(());
        }
        let journal: RelocationJournal =
            serde_json::from_slice(&crate::fs_ops::read(&journal_path).map_err(platform_error)?)
                .map_err(|error| invalid(format!("invalid model relocation journal: {error}")))?;
        if journal.version != 1
            || !journal.source.is_absolute()
            || journal.source == root
            || journal.source.file_name().and_then(|name| name.to_str()) != Some("models")
        {
            return Err(invalid("unsafe model relocation journal"));
        }
        if crate::fs_ops::exists(&journal.source).unwrap_or(false) {
            copy_dir_verified(&journal.source, &root)?;
            crate::fs_ops::remove_dir_all(&journal.source).map_err(platform_error)?;
        }
        crate::fs_ops::remove_file(journal_path).map_err(platform_error)
    }

    fn migrate_root_contents(&self, current: &Path, next: &Path) -> Result<(), BackendError> {
        if !crate::fs_ops::is_dir(current) {
            crate::fs_ops::create_dir_all(next).map_err(platform_error)?;
            return Ok(());
        }
        crate::fs_ops::create_dir_all(next).map_err(platform_error)?;
        for entry in crate::fs_ops::read_dir(current).map_err(platform_error)? {
            let entry = entry.map_err(platform_error)?;
            let source = entry.path();
            let destination = next.join(entry.file_name());
            copy_dir_verified(&source, &destination)?;
        }
        Ok(())
    }

    /// Remove only known, application-managed generic local ASR paths. Called
    /// for both the configured and default roots so migration cannot resurrect
    /// old downloads. Never remove the root, experimental packages or symlink targets.
    pub fn retire_generic_local_models(&self, root: &Path) -> Result<(), BackendError> {
        // A symlinked root grants no authority over the directory it points at.
        // The configured/default root itself must be an owned directory.
        if crate::fs_ops::symlink_metadata(root)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Ok(());
        }
        for entry in self.catalog.entries().iter().filter(|entry| {
            entry.target.runtime == LocalAsrRuntime::Generic
                && crate::LocalAsrModelId::from_wire_id(entry.target.model_id()).is_some()
        }) {
            let mut paths = legacy_source_candidates(root, &entry.target);
            paths.push(root.join(staging_dir_name(&entry.target)));
            for path in paths {
                let parent = path.parent().expect("known model path has a parent");
                if parent != root
                    && crate::fs_ops::symlink_metadata(parent)
                        .is_ok_and(|m| m.file_type().is_symlink())
                {
                    // A user-created indirection must not grant delete authority
                    // over an arbitrary directory outside the managed root.
                    continue;
                }
                let metadata = match crate::fs_ops::symlink_metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(platform_error(error)),
                };
                if metadata.is_dir() && !metadata.file_type().is_symlink() {
                    crate::fs_ops::remove_dir_all(&path).map_err(platform_error)?;
                } else {
                    crate::fs_ops::remove_file(&path).map_err(platform_error)?;
                }
            }
        }
        Ok(())
    }

    pub fn delete_model(&self, target: &LocalAsrTarget) -> Result<(), BackendError> {
        validate_model_id(target.model_id())?;
        if self.is_native(target)? {
            return Err(BackendError::new(
                BackendErrorCode::Unsupported,
                "native model deletion must use the runtime adapter",
            ));
        }
        if self.cancel_download(target)? {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "model download cancellation is pending",
            ));
        }
        let directory = self.model_dir(target)?;
        self.verified_files
            .lock()
            .expect("model verification lock poisoned")
            .remove(target);
        if crate::fs_ops::exists(&directory).unwrap_or(false) {
            crate::fs_ops::remove_dir_all(directory).map_err(platform_error)?;
        }
        self.cleanup_incomplete(target)
    }
}

fn migrate_ready_sentinel(model_dir: &Path) -> Result<(), BackendError> {
    if !crate::fs_ops::is_dir(model_dir) {
        return Ok(());
    }
    if crate::fs_ops::is_file(model_dir.join(MODEL_READY_SENTINEL)) {
        for legacy in [".openless-asr-ready", ".ready", "ready"] {
            let path = model_dir.join(legacy);
            if crate::fs_ops::is_file(&path) {
                crate::fs_ops::remove_file(path).map_err(platform_error)?;
            }
        }
        return Ok(());
    }
    for legacy in [".openless-asr-ready", ".ready", "ready"] {
        let source = model_dir.join(legacy);
        if crate::fs_ops::is_file(&source) {
            crate::fs_ops::rename(source, model_dir.join(MODEL_READY_SENTINEL))
                .map_err(platform_error)?;
            break;
        }
    }
    Ok(())
}

fn model_download_chunk_bytes(target: &LocalAsrTarget, configured: u64) -> u64 {
    if crate::experimental_asr::ExperimentalAsrModel::from_model_id(target.model_id()).is_some() {
        configured.clamp(1, 4 * 1024 * 1024)
    } else {
        configured.max(1)
    }
}

fn legacy_source_candidates(root: &Path, target: &LocalAsrTarget) -> Vec<PathBuf> {
    match target.runtime {
        LocalAsrRuntime::Generic => {
            let mut candidates = vec![root.join(target.model_id())];
            if target.model_id().starts_with("qwen3-asr-") {
                candidates.insert(0, root.join("qwen3-asr").join(target.model_id()));
            }
            candidates
        }
        LocalAsrRuntime::Foundry => vec![root.join("foundry-local")],
        LocalAsrRuntime::SherpaOnnx => vec![
            root.join("sherpa-onnx").join(target.model_id()),
            // Early 2.0 builds downloaded Sherpa aliases directly under the root.
            root.join(target.model_id()),
        ],
    }
}

fn migrate_legacy_q5(legacy_root: &Path, destination: &Path) -> Result<(), BackendError> {
    const FILE: &str = "ggml-large-v3-turbo-q5_0.bin";
    let source = legacy_root.join("whisper-large-v3-turbo").join(FILE);
    let target = destination.join(FILE);
    if crate::fs_ops::is_file(&source) && !crate::fs_ops::exists(&target).unwrap_or(false) {
        crate::fs_ops::create_dir_all(destination).map_err(platform_error)?;
        crate::fs_ops::copy(&source, &target).map_err(platform_error)?;
    }
    if crate::fs_ops::is_file(&source) && source_fully_copied(&source, &target)? {
        crate::fs_ops::remove_file(source).map_err(platform_error)?;
        let parent = legacy_root.join("whisper-large-v3-turbo");
        if crate::fs_ops::read_dir(&parent)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false)
        {
            crate::fs_ops::remove_dir(parent).map_err(platform_error)?;
        }
    }
    Ok(())
}

fn mark_ready_if_complete(
    entry: &ModelCatalogEntry,
    destination: &Path,
) -> Result<(), BackendError> {
    if crate::fs_ops::is_file(destination.join(MODEL_READY_SENTINEL)) {
        return Ok(());
    }
    let complete = match &entry.selector {
        ModelFileSelector::Exact(files) => files
            .iter()
            .all(|file| crate::fs_ops::is_file(destination.join(&file.local_path))),
        ModelFileSelector::Archive { required_paths, .. } => required_paths
            .iter()
            .all(|path| archive_required_path_is_complete(destination, path)),
        // Pinned artifacts need verified hashes from the downloader, not a legacy ready marker.
        ModelFileSelector::Pinned(_)
        | ModelFileSelector::QwenRepository
        | ModelFileSelector::Native => false,
    };
    if complete {
        crate::fs_ops::write(destination.join(MODEL_READY_SENTINEL), b"ready\n")
            .map_err(platform_error)?;
    }
    Ok(())
}

fn staging_dir_name(target: &LocalAsrTarget) -> String {
    match target.runtime {
        LocalAsrRuntime::Generic => format!(".{}.staging", target.model_id()),
        LocalAsrRuntime::Foundry => format!(".foundry-{}.staging", target.model_id()),
        LocalAsrRuntime::SherpaOnnx => format!(".sherpa-onnx-{}.staging", target.model_id()),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartialIndex {
    version: u8,
    files: BTreeMap<String, u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelocationJournal {
    version: u8,
    source: PathBuf,
}

fn trusted_partial_bytes(
    staging: &Path,
    expected: Option<&BTreeMap<String, u64>>,
    max_file_bytes: u64,
    max_total_bytes: u64,
) -> Result<Option<u64>, BackendError> {
    let index_path = staging.join(MODEL_PARTIAL_INDEX);
    if !crate::fs_ops::symlink_metadata(&index_path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
    {
        return Ok(None);
    }
    let partial = match crate::fs_ops::read(index_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PartialIndex>(&bytes).ok())
    {
        Some(partial) if partial.version == PARTIAL_INDEX_VERSION => partial,
        _ => return Ok(None),
    };
    let mut total = 0u64;
    for (path, offset) in &partial.files {
        if validate_model_path(path).is_err()
            || *offset > max_file_bytes
            || expected.is_some_and(|files| {
                files
                    .get(path)
                    .is_none_or(|expected_bytes| offset > expected_bytes)
            })
            || !crate::fs_ops::symlink_metadata(staging.join(path))
                .map(|metadata| metadata.file_type().is_file() && metadata.len() == *offset)
                .unwrap_or(false)
        {
            return Ok(None);
        }
        total = total.saturating_add(*offset);
        if total > max_total_bytes {
            return Ok(None);
        }
    }
    let mut staged_files = Vec::new();
    collect_relative_files(staging, staging, &mut staged_files).map_err(platform_error)?;
    if staged_files.into_iter().any(|relative| {
        relative != MODEL_PARTIAL_INDEX
            && relative != format!("{MODEL_PARTIAL_INDEX}.tmp")
            && !partial.files.contains_key(&relative)
    }) {
        return Ok(None);
    }
    Ok(Some(total))
}

fn restore_partial_index(
    staging: &Path,
    manifest: &ModelManifest,
) -> Result<PartialIndex, BackendError> {
    let index_path = staging.join(MODEL_PARTIAL_INDEX);
    let decoded = crate::fs_ops::read(&index_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PartialIndex>(&bytes).ok());
    let mut valid = decoded.is_some();
    let partial = decoded.unwrap_or_else(|| PartialIndex {
        version: PARTIAL_INDEX_VERSION,
        files: BTreeMap::new(),
    });
    valid &= partial.version == PARTIAL_INDEX_VERSION;
    let expected = manifest
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.size_bytes))
        .collect::<BTreeMap<_, _>>();
    for (path, offset) in &partial.files {
        valid &= validate_model_path(path).is_ok();
        valid &= expected
            .get(path.as_str())
            .is_some_and(|size| offset <= size);
        valid &= crate::fs_ops::metadata(staging.join(path))
            .map(|metadata| metadata.is_file() && metadata.len() == *offset)
            .unwrap_or(false);
    }
    let mut staged_files = Vec::new();
    collect_relative_files(staging, staging, &mut staged_files).map_err(platform_error)?;
    for relative in staged_files {
        if relative == MODEL_PARTIAL_INDEX || relative == format!("{MODEL_PARTIAL_INDEX}.tmp") {
            continue;
        }
        valid &= partial.files.contains_key(&relative);
    }
    if valid {
        return Ok(partial);
    }
    crate::fs_ops::remove_dir_all(staging).map_err(platform_error)?;
    crate::fs_ops::create_dir_all(staging).map_err(platform_error)?;
    Ok(PartialIndex {
        version: PARTIAL_INDEX_VERSION,
        files: BTreeMap::new(),
    })
}

fn collect_relative_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in crate::fs_ops::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            collect_relative_files(root, &entry.path(), files)?;
        } else {
            files.push(
                entry
                    .path()
                    .strip_prefix(root)
                    .expect("walked path stays below root")
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}

fn directory_size(path: &Path) -> std::io::Result<u64> {
    if !crate::fs_ops::exists(path).unwrap_or(false) {
        return Ok(0);
    }
    if crate::fs_ops::is_file(path) {
        return Ok(crate::fs_ops::metadata(path)?.len());
    }
    crate::fs_ops::read_dir(path)?.try_fold(0u64, |total, entry| {
        let size = directory_size(&entry?.path())?;
        Ok(total.saturating_add(size))
    })
}

const MODEL_CARD_DESCRIPTION_CHARS: usize = 280;

fn first_readme_paragraph(markdown: &str) -> String {
    for block in markdown.split("\n\n") {
        let block = block.trim();
        if block.is_empty() || block.starts_with("---") {
            continue;
        }
        let mut parts = Vec::new();
        for raw_line in block.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with('!')
                || line.starts_with('|')
                || line.starts_with("---")
                || line.starts_with('<')
                || is_link_only_line(line)
            {
                continue;
            }
            let stripped = strip_markdown_inline(line);
            if !stripped.is_empty() {
                parts.push(stripped);
            }
        }
        if !parts.is_empty() {
            return truncate_description(&parts.join(" "));
        }
    }
    String::new()
}

fn is_link_only_line(line: &str) -> bool {
    if line.contains("img.shields.io") || line.trim_start().starts_with("[![") {
        return true;
    }
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        if !rest[..open].chars().all(is_markdown_link_separator) {
            return false;
        }
        let tail = &rest[open + 1..];
        let Some(close) = tail.find("](") else {
            return false;
        };
        let after = &tail[close + 2..];
        let Some(end) = after.find(')') else {
            return false;
        };
        rest = &after[end + 1..];
    }
    rest.chars().all(is_markdown_link_separator)
}

fn is_markdown_link_separator(character: char) -> bool {
    character.is_whitespace() || matches!(character, '|' | ',' | '·' | '、')
}

fn strip_markdown_inline(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        output.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        if let Some(close) = tail.find("](") {
            let after = &tail[close + 2..];
            if let Some(end) = after.find(')') {
                let image = output.ends_with('!');
                if image {
                    output.pop();
                } else {
                    output.push_str(tail[..close].trim());
                }
                rest = &after[end + 1..];
                continue;
            }
        }
        output.push('[');
        rest = tail;
    }
    output.push_str(rest);
    output
        .replace("**", "")
        .replace(['`', '*', '_'], "")
        .trim()
        .to_string()
}

fn truncate_description(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MODEL_CARD_DESCRIPTION_CHARS {
        return text.to_string();
    }
    format!(
        "{}…",
        text.chars()
            .take(MODEL_CARD_DESCRIPTION_CHARS)
            .collect::<String>()
    )
}

fn write_partial_index(staging: &Path, partial: &PartialIndex) -> Result<(), BackendError> {
    let path = staging.join(MODEL_PARTIAL_INDEX);
    let temporary = staging.join(format!("{MODEL_PARTIAL_INDEX}.tmp"));
    let bytes = serde_json::to_vec(partial)
        .map_err(|error| BackendError::new(BackendErrorCode::Internal, error.to_string()))?;
    let mut file = crate::fs_ops::create_file(&temporary).map_err(platform_error)?;
    file.write_all(&bytes).map_err(platform_error)?;
    file.sync_all().map_err(platform_error)?;
    if crate::fs_ops::exists(&path).unwrap_or(false) {
        crate::fs_ops::remove_file(&path).map_err(platform_error)?;
    }
    crate::fs_ops::rename(temporary, path).map_err(platform_error)
}

fn copy_dir_missing(source: &Path, destination: &Path) -> std::io::Result<()> {
    if crate::fs_ops::is_dir(source) {
        crate::fs_ops::create_dir_all(destination)?;
        for entry in crate::fs_ops::read_dir(source)? {
            let entry = entry?;
            copy_dir_missing(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if !crate::fs_ops::exists(destination).unwrap_or(false) {
        crate::fs_ops::copy(source, destination)?;
    }
    Ok(())
}

fn copy_legacy_entry_missing(
    entry: &ModelCatalogEntry,
    source: &Path,
    destination: &Path,
) -> Result<(), BackendError> {
    match &entry.selector {
        ModelFileSelector::Exact(files) => {
            crate::fs_ops::create_dir_all(destination).map_err(platform_error)?;
            for file in files {
                let source_file = source.join(&file.local_path);
                let destination_file = destination.join(&file.local_path);
                if crate::fs_ops::is_file(&source_file)
                    && !crate::fs_ops::exists(&destination_file).unwrap_or(false)
                {
                    if let Some(parent) = destination_file.parent() {
                        crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
                    }
                    crate::fs_ops::copy(source_file, destination_file).map_err(platform_error)?;
                }
            }
            for sentinel in [
                MODEL_READY_SENTINEL,
                ".openless-asr-ready",
                ".ready",
                "ready",
            ] {
                let source_file = source.join(sentinel);
                let destination_file = destination.join(sentinel);
                if crate::fs_ops::is_file(&source_file)
                    && !crate::fs_ops::exists(&destination_file).unwrap_or(false)
                {
                    crate::fs_ops::copy(source_file, destination_file).map_err(platform_error)?;
                }
            }
            Ok(())
        }
        ModelFileSelector::Pinned(_)
        | ModelFileSelector::QwenRepository
        | ModelFileSelector::Archive { .. } => {
            copy_dir_missing(source, destination).map_err(platform_error)
        }
        ModelFileSelector::Native => Ok(()),
    }
}

fn copy_dir_verified(source: &Path, destination: &Path) -> Result<(), BackendError> {
    if crate::fs_ops::is_dir(source) {
        if crate::fs_ops::exists(destination).unwrap_or(false)
            && !crate::fs_ops::is_dir(destination)
        {
            return Err(invalid(format!(
                "model relocation conflicts with file {}",
                destination.display()
            )));
        }
        crate::fs_ops::create_dir_all(destination).map_err(platform_error)?;
        for entry in crate::fs_ops::read_dir(source).map_err(platform_error)? {
            let entry = entry.map_err(platform_error)?;
            copy_dir_verified(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if crate::fs_ops::exists(destination).unwrap_or(false) {
        if !crate::fs_ops::is_file(destination)
            || crate::fs_ops::metadata(source)
                .map_err(platform_error)?
                .len()
                != crate::fs_ops::metadata(destination)
                    .map_err(platform_error)?
                    .len()
            || sha256_file(source)? != sha256_file(destination)?
        {
            return Err(invalid(format!(
                "model relocation found conflicting file {}",
                destination.display()
            )));
        }
    } else {
        if let Some(parent) = destination.parent() {
            crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
        }
        crate::fs_ops::copy(source, destination).map_err(platform_error)?;
    }
    Ok(())
}

fn source_fully_copied(source: &Path, destination: &Path) -> Result<bool, BackendError> {
    if crate::fs_ops::is_dir(source) {
        if !crate::fs_ops::is_dir(destination) {
            return Ok(false);
        }
        for entry in crate::fs_ops::read_dir(source).map_err(platform_error)? {
            let entry = entry.map_err(platform_error)?;
            let source_path = entry.path();
            let mut destination_path = destination.join(entry.file_name());
            if crate::fs_ops::is_file(&source_path)
                && matches!(
                    entry.file_name().to_str(),
                    Some(".openless-asr-ready" | ".ready" | "ready")
                )
                && crate::fs_ops::is_file(destination.join(MODEL_READY_SENTINEL))
            {
                destination_path = destination.join(MODEL_READY_SENTINEL);
            }
            if !source_fully_copied(&source_path, &destination_path)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if !crate::fs_ops::is_file(destination) {
        return Ok(false);
    }
    Ok(crate::fs_ops::metadata(source)
        .map_err(platform_error)?
        .len()
        == crate::fs_ops::metadata(destination)
            .map_err(platform_error)?
            .len()
        && sha256_file(source)? == sha256_file(destination)?)
}

fn remove_path(path: &Path) -> Result<(), BackendError> {
    if crate::fs_ops::is_dir(path) {
        crate::fs_ops::remove_dir_all(path).map_err(platform_error)
    } else if crate::fs_ops::exists(path).unwrap_or(false) {
        crate::fs_ops::remove_file(path).map_err(platform_error)
    } else {
        Ok(())
    }
}

fn remove_marker_only_directory(path: &Path) -> Result<(), BackendError> {
    if !crate::fs_ops::is_dir(path) {
        return Ok(());
    }
    let entries = crate::fs_ops::read_dir(path)
        .map_err(platform_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(platform_error)?;
    if !entries.is_empty()
        && entries.iter().all(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_file())
                && matches!(
                    entry.file_name().to_str(),
                    Some(MODEL_READY_SENTINEL | ".openless-asr-ready" | ".ready" | "ready")
                )
        })
    {
        crate::fs_ops::remove_dir_all(path).map_err(platform_error)?;
    }
    Ok(())
}

fn write_relocation_journal(root: &Path, source: &Path) -> Result<(), BackendError> {
    let path = root.join(MODEL_RELOCATION_JOURNAL);
    let temporary = root.join(format!("{MODEL_RELOCATION_JOURNAL}.tmp"));
    let bytes = serde_json::to_vec(&RelocationJournal {
        version: 1,
        source: source.to_path_buf(),
    })
    .map_err(|error| BackendError::new(BackendErrorCode::Internal, error.to_string()))?;
    let mut file = crate::fs_ops::create_file(&temporary).map_err(platform_error)?;
    file.write_all(&bytes).map_err(platform_error)?;
    file.sync_all().map_err(platform_error)?;
    if crate::fs_ops::exists(&path).unwrap_or(false) {
        crate::fs_ops::remove_file(&path).map_err(platform_error)?;
    }
    crate::fs_ops::rename(temporary, path).map_err(platform_error)
}

fn commit_staging(staging: &Path, destination: &Path) -> Result<(), BackendError> {
    if let Some(parent) = destination.parent() {
        crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
    }
    let backup = destination.with_file_name(format!(
        ".{}.previous-{}",
        destination
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("model"),
        uuid::Uuid::new_v4().simple()
    ));
    let had_previous = crate::fs_ops::exists(destination).unwrap_or(false);
    if had_previous {
        crate::fs_ops::rename(destination, &backup).map_err(platform_error)?;
    }
    if let Err(error) = crate::fs_ops::rename(staging, destination) {
        if had_previous {
            let _ = crate::fs_ops::rename(&backup, destination);
        }
        return Err(platform_error(error));
    }
    if had_previous {
        crate::fs_ops::remove_dir_all(backup).map_err(platform_error)?;
    }
    Ok(())
}

fn validate_range_response(
    response: &ModelTransportResponse,
    start: u64,
    end: u64,
    total: u64,
) -> Result<(), BackendError> {
    let received = response.bytes.len() as u64;
    if response
        .metadata
        .content_length
        .is_some_and(|length| length != received)
    {
        return Err(invalid(
            "model response Content-Length does not match its body",
        ));
    }
    match response.status {
        200 if start == 0 && received == total => Ok(()),
        200 | 206 if received == end - start + 1 => match &response.metadata.content_range {
            Some(range) if range.start == start && range.end == end && range.total == total => {
                Ok(())
            }
            _ => Err(invalid(
                "model response Content-Range does not match the request",
            )),
        },
        status => Err(BackendError::new(
            BackendErrorCode::Provider,
            format!("unexpected model HTTP status or length: {status}"),
        )),
    }
}

fn sha256_file(path: &Path) -> Result<String, BackendError> {
    let mut file = crate::fs_ops::open_file(path).map_err(platform_error)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(platform_error)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn validate_model_id(value: &str) -> Result<(), BackendError> {
    if value.is_empty()
        || value.len() > 128
        || value.contains('/')
        || value.contains('\\')
        || value.contains('\0')
        || value == "."
        || value == ".."
    {
        return Err(invalid("invalid model id"));
    }
    Ok(())
}

pub fn validate_model_path(value: &str) -> Result<(), BackendError> {
    let path = Path::new(value);
    if value.is_empty()
        || path.is_absolute()
        || value.contains('\\')
        || value.contains('\0')
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(invalid("model manifest contains an unsafe path"));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct HfTreeEntry {
    #[serde(rename = "type")]
    entry_type: String,
    path: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    lfs: Option<HfLfs>,
}

#[derive(Debug, Deserialize)]
struct HfLfs {
    oid: String,
    size: u64,
}

#[derive(Debug, Deserialize)]
struct ModelScopeFileEntry {
    #[serde(rename = "Type")]
    entry_type: String,
    #[serde(rename = "Path")]
    path: String,
    #[serde(rename = "Size")]
    size: u64,
    #[serde(rename = "Sha256")]
    sha256: String,
}

pub fn parse_hf_tree_page(
    repository: &str,
    model_id: &str,
    entries: &[serde_json::Value],
) -> Result<Vec<ModelFile>, BackendError> {
    let catalog = ModelCatalog::standard();
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.target.model_id() == model_id && entry.repository == repository)
        .ok_or_else(|| invalid("model is not present in the Core catalog"))?;
    parse_hf_tree_page_for_entry(entry, entries, "https://huggingface.co")
}

/// Merge paginated Hugging Face tree responses while rejecting duplicate paths
/// across page boundaries.
pub fn merge_hf_tree_pages(
    repository: &str,
    model_id: &str,
    pages: &[Vec<serde_json::Value>],
) -> Result<Vec<ModelFile>, BackendError> {
    merge_hf_tree_pages_with_base(repository, model_id, pages, "https://huggingface.co")
}

pub fn merge_hf_tree_pages_with_base(
    repository: &str,
    model_id: &str,
    pages: &[Vec<serde_json::Value>],
    base_url: &str,
) -> Result<Vec<ModelFile>, BackendError> {
    let catalog = ModelCatalog::standard();
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.target.model_id() == model_id && entry.repository == repository)
        .ok_or_else(|| invalid("model is not present in the Core catalog"))?;
    merge_hf_tree_pages_for_entry(entry, pages, base_url)
}

fn manifest_from_hf_pages(
    entry: &ModelCatalogEntry,
    pages: &[Vec<serde_json::Value>],
    base_url: &str,
    max_total_bytes: u64,
) -> Result<ModelManifest, BackendError> {
    let files = merge_hf_tree_pages_for_entry(entry, pages, base_url)?;
    let manifest = ModelManifest::new(entry.target.clone(), entry.repository.clone(), files)?;
    if manifest.total_bytes > max_total_bytes {
        return Err(invalid("model exceeds the configured total size limit"));
    }
    Ok(manifest)
}

fn merge_hf_tree_pages_for_entry(
    entry: &ModelCatalogEntry,
    pages: &[Vec<serde_json::Value>],
    base_url: &str,
) -> Result<Vec<ModelFile>, BackendError> {
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    for page in pages {
        for file in parse_hf_tree_page_for_entry(entry, page, base_url)? {
            if !seen.insert(file.path.clone()) {
                return Err(invalid("duplicate file across Hugging Face tree pages"));
            }
            files.push(file);
        }
    }
    if files.is_empty() {
        return Err(invalid(
            "Hugging Face tree returned no selected model files",
        ));
    }
    if let ModelFileSelector::Exact(expected) = &entry.selector {
        let actual = files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<BTreeSet<_>>();
        let missing = expected
            .iter()
            .find(|file| !actual.contains(file.local_path.as_str()));
        if let Some(missing) = missing {
            return Err(invalid(format!(
                "Hugging Face tree is missing required model file {}",
                missing.remote_path
            )));
        }
    }
    Ok(files)
}

fn parse_hf_tree_page_for_entry(
    catalog_entry: &ModelCatalogEntry,
    entries: &[serde_json::Value],
    base_url: &str,
) -> Result<Vec<ModelFile>, BackendError> {
    validate_model_id(catalog_entry.target.model_id())?;
    validate_repository(&catalog_entry.repository)?;
    let base_url = base_url.trim_end_matches('/');
    validate_model_url(&format!("{base_url}/"))?;
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    for value in entries {
        let entry: HfTreeEntry = serde_json::from_value(value.clone())
            .map_err(|_| invalid("invalid Hugging Face tree entry"))?;
        if entry.entry_type != "file" {
            continue;
        }
        validate_model_path(&entry.path)?;
        let Some(local_path) = catalog_entry.selector.local_path(&entry.path) else {
            continue;
        };
        validate_model_path(&local_path)?;
        if !seen.insert(local_path.clone()) {
            return Err(invalid("duplicate selected file in model tree"));
        }
        let (size_bytes, sha256) = match entry.lfs {
            Some(lfs) => (lfs.size, Some(parse_lfs_sha256(&lfs.oid)?)),
            None => (
                entry
                    .size
                    .ok_or_else(|| invalid("model file size is missing"))?,
                None,
            ),
        };
        if size_bytes == 0 || size_bytes > DEFAULT_MODEL_MAX_FILE_BYTES {
            return Err(invalid(
                "model file size is invalid or exceeds the configured limit",
            ));
        }
        files.push(ModelFile {
            url: format!(
                "{base_url}/{}/resolve/main/{}",
                catalog_entry.repository, entry.path
            ),
            path: local_path,
            size_bytes,
            sha256,
        });
    }
    Ok(files)
}

fn parse_modelscope_files(
    catalog_entry: &ModelCatalogEntry,
    repository: &str,
    entries: &[serde_json::Value],
) -> Result<Vec<ModelFile>, BackendError> {
    validate_model_id(catalog_entry.target.model_id())?;
    validate_repository(repository)?;
    if catalog_entry.modelscope_repository.as_deref() != Some(repository) {
        return Err(invalid("model is not present in the ModelScope catalog"));
    }
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    for value in entries {
        let entry: ModelScopeFileEntry = serde_json::from_value(value.clone())
            .map_err(|_| invalid("invalid ModelScope file entry"))?;
        if entry.entry_type != "blob" {
            continue;
        }
        validate_model_path(&entry.path)?;
        let Some(local_path) = catalog_entry.selector.local_path(&entry.path) else {
            continue;
        };
        validate_model_path(&local_path)?;
        if !seen.insert(local_path.clone()) {
            return Err(invalid("duplicate selected file in ModelScope repository"));
        }
        if entry.size == 0 || entry.size > DEFAULT_MODEL_MAX_FILE_BYTES {
            return Err(invalid(
                "ModelScope file size is invalid or exceeds the configured limit",
            ));
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid("invalid ModelScope file sha256"));
        }
        let mut url = url::Url::parse(&format!(
            "{MODELSCOPE_BASE_URL}/api/v1/models/{repository}/repo"
        ))
        .map_err(|_| invalid("invalid ModelScope download URL"))?;
        url.query_pairs_mut()
            .append_pair("Revision", "master")
            .append_pair("FilePath", &entry.path);
        files.push(ModelFile {
            path: local_path,
            url: url.into(),
            size_bytes: entry.size,
            sha256: Some(entry.sha256.to_ascii_lowercase()),
        });
    }
    if files.is_empty() {
        return Err(invalid(
            "ModelScope repository returned no selected model files",
        ));
    }
    if let ModelFileSelector::Exact(expected) = &catalog_entry.selector {
        let actual = files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<BTreeSet<_>>();
        if let Some(missing) = expected
            .iter()
            .find(|file| !actual.contains(file.local_path.as_str()))
        {
            return Err(invalid(format!(
                "ModelScope repository is missing required model file {}",
                missing.remote_path
            )));
        }
    }
    Ok(files)
}

/// The Hugging Face tree API returns `lfs.oid` as a bare SHA-256 hex digest;
/// the `sha256:`-prefixed form (as in Git LFS pointer files) is accepted too.
fn parse_lfs_sha256(oid: &str) -> Result<String, BackendError> {
    let digest = oid.strip_prefix("sha256:").unwrap_or(oid);
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("invalid Hugging Face LFS sha256 oid"));
    }
    Ok(digest.to_ascii_lowercase())
}

fn qwen_model_file(path: &str) -> bool {
    const EXACT: &[&str] = &[
        "added_tokens.json",
        "chat_template.jinja",
        "config.json",
        "generation_config.json",
        "merges.txt",
        "model.safetensors",
        "model.safetensors.index.json",
        "preprocessor_config.json",
        "special_tokens_map.json",
        "tokenizer.json",
        "tokenizer_config.json",
        "vocab.json",
    ];
    let lower = path.to_ascii_lowercase();
    EXACT.contains(&lower.as_str())
        || (lower.starts_with("model-") && lower.ends_with(".safetensors"))
}

fn next_hf_link(
    header: &str,
    current_url: &str,
    base_url: &str,
) -> Result<Option<String>, BackendError> {
    let base = url::Url::parse(&format!("{}/", base_url.trim_end_matches('/')))
        .map_err(|_| invalid("invalid Hugging Face base URL"))?;
    let current =
        url::Url::parse(current_url).map_err(|_| invalid("invalid Hugging Face pagination URL"))?;
    for value in header.split(',') {
        let mut parts = value.trim().split(';');
        let target = parts.next().unwrap_or_default().trim();
        let is_next = parts.any(|part| {
            part.trim()
                .strip_prefix("rel=")
                .map(|rel| rel.trim_matches('"') == "next")
                .unwrap_or(false)
        });
        if !is_next {
            continue;
        }
        let target = target
            .strip_prefix('<')
            .and_then(|value| value.strip_suffix('>'))
            .ok_or_else(|| invalid("invalid Hugging Face Link header"))?;
        let next = current
            .join(target)
            .map_err(|_| invalid("invalid Hugging Face next-page URL"))?;
        if next.scheme() != base.scheme()
            || next.host_str() != base.host_str()
            || next.port_or_known_default() != base.port_or_known_default()
        {
            return Err(invalid("Hugging Face pagination changed origin"));
        }
        return Ok(Some(next.into()));
    }
    Ok(None)
}

fn validate_repository(repository: &str) -> Result<(), BackendError> {
    if repository.trim().is_empty()
        || repository.contains('\\')
        || repository.contains("..")
        || repository.starts_with('/')
        || repository.chars().any(|character| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | '/'))
        })
    {
        return Err(invalid("model repository is invalid"));
    }
    Ok(())
}

fn modelscope_repository(entry: &ModelCatalogEntry) -> Result<&str, BackendError> {
    entry.modelscope_repository.as_deref().ok_or_else(|| {
        BackendError::new(
            BackendErrorCode::Unsupported,
            "selected model has no official ModelScope repository",
        )
    })
}

fn expand_tar_bz2_archive(
    staging: &Path,
    spec: &ModelArchiveSpec,
    max_file_bytes: u64,
    max_total_bytes: u64,
) -> Result<(), BackendError> {
    validate_model_path(&spec.file_path)?;
    validate_model_path(&spec.root_dir)?;
    let extraction = staging.join(format!(
        ".archive-extract-{}",
        uuid::Uuid::new_v4().simple()
    ));
    crate::fs_ops::create_dir_all(&extraction).map_err(platform_error)?;
    let mut extraction_guard = ArchiveStagingGuard {
        path: extraction.clone(),
        committed: false,
    };
    let archive_file =
        crate::fs_ops::open_file(staging.join(&spec.file_path)).map_err(platform_error)?;
    let decoder = bzip2::read::BzDecoder::new(archive_file);
    let mut archive = tar::Archive::new(decoder);
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for entry in archive.entries().map_err(platform_error)? {
        let mut entry = entry.map_err(platform_error)?;
        let path = entry.path().map_err(platform_error)?.into_owned();
        let raw = path.to_string_lossy().replace('\\', "/");
        validate_model_path(&raw)?;
        let relative = path
            .strip_prefix(&spec.root_dir)
            .map_err(|_| invalid("model archive entry is outside its declared root"))?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let relative = relative.to_string_lossy().replace('\\', "/");
        validate_model_path(&relative)?;
        if matches!(
            relative.as_str(),
            MODEL_READY_SENTINEL | MODEL_PARTIAL_INDEX
        ) || !seen.insert(relative.clone())
        {
            return Err(invalid(
                "model archive contains a reserved or duplicate path",
            ));
        }
        let output = extraction.join(&relative);
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            crate::fs_ops::create_dir_all(&output).map_err(platform_error)?;
            continue;
        }
        if !kind.is_file() {
            return Err(invalid(
                "model archive links and special files are not supported",
            ));
        }
        let size = entry.size();
        total = total
            .checked_add(size)
            .ok_or_else(|| invalid("model archive size overflowed"))?;
        if size > max_file_bytes || total > max_total_bytes {
            return Err(invalid("model archive exceeds the configured size limit"));
        }
        if let Some(parent) = output.parent() {
            crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
        }
        let mode = entry.header().mode().map_err(platform_error)?;
        let modified = entry.header().mtime().ok();
        crate::fs_ops::write_archive_file(&output, &mut entry, mode, modified)
            .map_err(platform_error)?;
    }
    for required in &spec.required_paths {
        validate_model_path(required)?;
        if !archive_required_path_is_complete(&extraction, required) {
            return Err(invalid(format!(
                "model archive is missing required path {required}"
            )));
        }
    }
    crate::fs_ops::remove_file(staging.join(&spec.file_path)).map_err(platform_error)?;
    for entry in crate::fs_ops::read_dir(&extraction).map_err(platform_error)? {
        let entry = entry.map_err(platform_error)?;
        crate::fs_ops::rename(entry.path(), staging.join(entry.file_name()))
            .map_err(platform_error)?;
    }
    crate::fs_ops::remove_dir(&extraction).map_err(platform_error)?;
    extraction_guard.committed = true;
    Ok(())
}

pub fn extract_archive_safely(
    bytes: &[u8],
    destination: &Path,
    max_file_bytes: u64,
) -> Result<(), BackendError> {
    if !destination.is_absolute() {
        return Err(invalid("archive destination must be absolute"));
    }
    let staging = destination.with_file_name(format!(
        ".{}.archive-staging-{}",
        destination
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("model"),
        uuid::Uuid::new_v4().simple()
    ));
    if crate::fs_ops::exists(&staging).unwrap_or(false) {
        crate::fs_ops::remove_dir_all(&staging).map_err(platform_error)?;
    }
    crate::fs_ops::create_dir_all(&staging).map_err(platform_error)?;
    let mut staging_guard = ArchiveStagingGuard {
        path: staging.clone(),
        committed: false,
    };
    let reader = std::io::Cursor::new(bytes);
    let mut archive = match zip::ZipArchive::new(reader) {
        Ok(archive) => archive,
        Err(error) => {
            return Err(invalid(error.to_string()));
        }
    };
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| invalid(error.to_string()))?;
        let name = entry
            .name()
            .map_err(|error| invalid(error.to_string()))?
            .into_owned();
        validate_model_path(&name)?;
        if matches!(name.as_str(), MODEL_READY_SENTINEL | MODEL_PARTIAL_INDEX)
            || !seen.insert(name.clone())
        {
            return Err(invalid("archive contains a reserved or duplicate path"));
        }
        if entry.is_dir() {
            continue;
        }
        if entry.size() > max_file_bytes {
            return Err(invalid("archive entry exceeds the configured size limit"));
        }
        total = total
            .checked_add(entry.size())
            .ok_or_else(|| invalid("archive size overflowed"))?;
        if total > DEFAULT_MODEL_MAX_TOTAL_BYTES {
            return Err(invalid("archive exceeds the configured total size limit"));
        }
        let output = staging.join(name);
        if let Some(parent) = output.parent() {
            crate::fs_ops::create_dir_all(parent).map_err(platform_error)?;
        }
        let mut file = crate::fs_ops::create_file(output).map_err(platform_error)?;
        std::io::copy(&mut entry, &mut file).map_err(platform_error)?;
    }
    commit_staging(&staging, destination)?;
    staging_guard.committed = true;
    Ok(())
}

struct ArchiveStagingGuard {
    path: PathBuf,
    committed: bool,
}

struct ActiveDownloadGuard {
    active: Arc<Mutex<HashMap<LocalAsrTarget, Arc<AtomicBool>>>>,
    target: LocalAsrTarget,
    cancelled: Arc<AtomicBool>,
}

impl Drop for ActiveDownloadGuard {
    fn drop(&mut self) {
        let mut active = self.active.lock().expect("model download lock poisoned");
        if active
            .get(&self.target)
            .is_some_and(|current| Arc::ptr_eq(current, &self.cancelled))
        {
            active.remove(&self.target);
        }
    }
}

impl Drop for ArchiveStagingGuard {
    fn drop(&mut self) {
        if !self.committed {
            let _ = crate::fs_ops::remove_dir_all(&self.path);
        }
    }
}

fn invalid(message: impl Into<String>) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message)
}

pub fn validate_model_url(value: &str) -> Result<(), BackendError> {
    let parsed = url::Url::parse(value).map_err(|_| invalid("model file URL is invalid"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(invalid("model file URL must use http or https"));
    }
    Ok(())
}
fn archive_file_name(value: &str) -> Option<String> {
    url::Url::parse(value)
        .ok()?
        .path_segments()?
        .next_back()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}
fn platform_error(error: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Platform, error.to_string())
}
fn cancelled_error() -> BackendError {
    BackendError::new(BackendErrorCode::Cancelled, "model operation cancelled")
}

async fn wait_until_cancelled(cancelled: Arc<AtomicBool>) {
    while !cancelled.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experimental_ranges_are_bounded_without_changing_windows_transfers() {
        for model in crate::experimental_asr::ExperimentalAsrModel::ALL {
            assert_eq!(
                model_download_chunk_bytes(&model.target(), DEFAULT_MODEL_CHUNK_BYTES),
                4 * 1024 * 1024
            );
            assert_eq!(model_download_chunk_bytes(&model.target(), 4), 4);
            assert_eq!(model_download_chunk_bytes(&model.target(), 0), 1);
        }
        let windows =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        assert_eq!(
            model_download_chunk_bytes(&windows, DEFAULT_MODEL_CHUNK_BYTES),
            DEFAULT_MODEL_CHUNK_BYTES
        );
        let legacy = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-small").unwrap();
        assert_eq!(
            model_download_chunk_bytes(&legacy, DEFAULT_MODEL_CHUNK_BYTES),
            DEFAULT_MODEL_CHUNK_BYTES
        );
    }
    use std::sync::atomic::AtomicUsize;

    struct FakeTransport {
        calls: Arc<AtomicUsize>,
        body: Vec<u8>,
        ignore_range: bool,
    }

    struct BlockingTransport {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Semaphore>,
        body: Vec<u8>,
    }

    struct BlockingMetadataTransport {
        entered: Arc<tokio::sync::Notify>,
    }

    struct ModelCardTransport {
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl ModelTransport for ModelCardTransport {
        fn request(
            &self,
            request: ModelTransportRequest,
        ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>> {
            self.calls.lock().unwrap().push(request.url.clone());
            let bytes = if request.url.contains("/api/models/") {
                br#"{"downloads":7,"likes":3,"cardData":{}}"#.to_vec()
            } else {
                b"---\nlicense: apache-2.0\n---\n\n# Model\n\n[English](en) | [Chinese](zh)\n\nThe **first** [useful paragraph](https://example.test).\n\n## Details"
                    .to_vec()
            };
            Box::pin(async move {
                Ok(ModelTransportResponse {
                    status: 200,
                    metadata: ModelHttpMetadata {
                        content_length: Some(bytes.len() as u64),
                        ..ModelHttpMetadata::default()
                    },
                    bytes,
                })
            })
        }
    }

    impl ModelTransport for BlockingMetadataTransport {
        fn request(
            &self,
            _: ModelTransportRequest,
        ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>> {
            let entered = Arc::clone(&self.entered);
            Box::pin(async move {
                entered.notify_one();
                std::future::pending().await
            })
        }
    }

    impl ModelTransport for BlockingTransport {
        fn request(
            &self,
            request: ModelTransportRequest,
        ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>> {
            let entered = Arc::clone(&self.entered);
            let release = Arc::clone(&self.release);
            let body = self.body.clone();
            Box::pin(async move {
                entered.notify_one();
                let permit = release.acquire_owned().await.unwrap();
                permit.forget();
                let (start, end) = request.range.unwrap();
                let bytes = body[start as usize..=end as usize].to_vec();
                Ok(ModelTransportResponse {
                    status: 206,
                    metadata: ModelHttpMetadata {
                        content_length: Some(bytes.len() as u64),
                        content_range: Some(ModelContentRange {
                            start,
                            end,
                            total: body.len() as u64,
                        }),
                        link: None,
                    },
                    bytes,
                })
            })
        }
    }
    impl ModelTransport for FakeTransport {
        fn request(
            &self,
            request: ModelTransportRequest,
        ) -> BoxFuture<'static, Result<ModelTransportResponse, BackendError>> {
            let calls = Arc::clone(&self.calls);
            let body = self.body.clone();
            let ignore_range = self.ignore_range;
            Box::pin(async move {
                calls.fetch_add(1, Ordering::Relaxed);
                let total = body.len() as u64;
                let (status, bytes, content_range) = match request.range {
                    Some(_) if ignore_range => (200, body, None),
                    Some((start, end)) => {
                        let bytes =
                            body[start as usize..=(end as usize).min(body.len() - 1)].to_vec();
                        (206, bytes, Some(ModelContentRange { start, end, total }))
                    }
                    None => (200, body, None),
                };
                assert!(bytes.len() as u64 <= request.max_response_bytes);
                Ok(ModelTransportResponse {
                    status,
                    metadata: ModelHttpMetadata {
                        content_length: Some(bytes.len() as u64),
                        content_range,
                        link: None,
                    },
                    bytes,
                })
            })
        }
    }

    #[test]
    fn path_validation_rejects_traversal_and_absolute_names() {
        assert!(validate_model_path("weights/model.bin").is_ok());
        assert!(validate_model_path("../model.bin").is_err());
        assert!(validate_model_path("/tmp/model.bin").is_err());
        assert!(validate_model_path("C:\\\\model.bin").is_err());
    }

    #[test]
    fn hf_tree_uses_catalog_selector_and_lfs_checksum() {
        let checksum = "a".repeat(64);
        let entries = vec![
            serde_json::json!({"type":"directory","path":"nested"}),
            serde_json::json!({"type":"file","path":"ggml-base.bin","size":3}),
            serde_json::json!({"type":"file","path":"ggml-small.bin","size":3,"lfs":{"oid":format!("sha256:{checksum}"),"size":4}}),
        ];
        let files = parse_hf_tree_page("ggerganov/whisper.cpp", "whisper-small", &entries).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "ggml-small.bin");
        assert_eq!(files[0].size_bytes, 4);
        assert_eq!(files[0].sha256.as_deref(), Some(checksum.as_str()));
        assert!(parse_hf_tree_page(
            "ggerganov/whisper.cpp",
            "whisper-small",
            &[serde_json::json!({"type":"file","path":"../x"})]
        )
        .is_err());
    }

    #[test]
    fn hf_tree_accepts_bare_lfs_oid_from_live_api() {
        // Shape returned by huggingface.co and hf-mirror.com for Qwen/Qwen3-ASR-0.6B
        // (2026-09-13): `lfs.oid` is the bare hex digest, without a `sha256:` prefix.
        let entries = vec![serde_json::json!({
            "type": "file",
            "oid": "3d4b2a1f0e9c8b7a6d5e4f3a2b1c0d9e8f7a6b5c",
            "size": 1876091704u64,
            "path": "model.safetensors",
            "lfs": {
                "oid": "79d6cbd4c98c7bbffe9db2edac07f56cd6637d0d5944b27f6c2b8353840323ea",
                "size": 1876091704u64,
                "pointerSize": 135
            }
        })];
        let files = parse_hf_tree_page("Qwen/Qwen3-ASR-0.6B", "qwen3-asr-0.6b", &entries).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "model.safetensors");
        assert_eq!(files[0].size_bytes, 1_876_091_704);
        assert_eq!(
            files[0].sha256.as_deref(),
            Some("79d6cbd4c98c7bbffe9db2edac07f56cd6637d0d5944b27f6c2b8353840323ea")
        );
    }

    #[test]
    fn modelscope_uses_explicit_catalog_repository_and_checksum() {
        let catalog = ModelCatalog::standard();
        let qwen = catalog
            .find(LocalAsrRuntime::Generic, "qwen3-asr-0.6b")
            .unwrap();
        let checksum = "a".repeat(64);
        let files = parse_modelscope_files(
            qwen,
            "Qwen/Qwen3-ASR-0.6B",
            &[
                serde_json::json!({"Type":"blob","Path":"config.json","Size":6193,"Sha256":checksum}),
                serde_json::json!({"Type":"blob","Path":"README.md","Size":10,"Sha256":"b".repeat(64)}),
            ],
        )
        .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "config.json");
        assert_eq!(files[0].sha256.as_deref(), Some(checksum.as_str()));
        let url = url::Url::parse(&files[0].url).unwrap();
        assert_eq!(url.host_str(), Some("modelscope.cn"));
        assert!(url
            .query_pairs()
            .any(|(key, value)| key == "FilePath" && value == "config.json"));

        assert!(catalog
            .find(LocalAsrRuntime::Generic, "whisper-small")
            .unwrap()
            .modelscope_repository
            .is_none());
    }

    #[test]
    fn hf_link_pagination_accepts_same_origin_and_rejects_redirected_origin() {
        let current = "https://huggingface.co/api/models/org/model/tree/main?limit=1000";
        assert_eq!(
            next_hf_link(
                "<https://huggingface.co/api/models/org/model/tree/main?cursor=next>; rel=\"next\"",
                current,
                "https://huggingface.co",
            )
            .unwrap()
            .as_deref(),
            Some("https://huggingface.co/api/models/org/model/tree/main?cursor=next")
        );
        assert!(next_hf_link(
            "<https://evil.example/tree?cursor=next>; rel=\"next\"",
            current,
            "https://huggingface.co",
        )
        .is_err());
    }

    #[test]
    fn range_contract_accepts_complete_or_exact_partial_responses() {
        let complete = ModelTransportResponse {
            status: 200,
            bytes: vec![0; 4],
            metadata: ModelHttpMetadata {
                content_length: Some(4),
                ..ModelHttpMetadata::default()
            },
        };
        assert!(validate_range_response(&complete, 0, 3, 4).is_ok());
        let partial = ModelTransportResponse {
            status: 206,
            bytes: vec![0; 2],
            metadata: ModelHttpMetadata {
                content_length: Some(2),
                content_range: Some(ModelContentRange {
                    start: 2,
                    end: 3,
                    total: 4,
                }),
                link: None,
            },
        };
        assert!(validate_range_response(&partial, 2, 3, 4).is_ok());
        assert!(validate_range_response(&partial, 0, 1, 4).is_err());
        let modelscope_partial = ModelTransportResponse {
            status: 200,
            ..partial
        };
        assert!(validate_range_response(&modelscope_partial, 2, 3, 4).is_ok());
    }

    #[tokio::test]
    async fn download_resumes_ranges_and_writes_ready_sentinel() {
        let root =
            std::env::temp_dir().join(format!("openless-model-store-{}", uuid::Uuid::new_v4()));
        let body = b"0123456789".to_vec();
        let calls = Arc::new(AtomicUsize::new(0));
        let transport = Arc::new(FakeTransport {
            calls: Arc::clone(&calls),
            body: body.clone(),
            ignore_range: false,
        });
        let mut config = ModelStoreConfig::new(root.clone()).unwrap();
        config.chunk_size_bytes = 4;
        let store = ModelStore::with_transport(config, transport);
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b").unwrap();
        let manifest = ModelManifest::new(
            target.clone(),
            "org/demo",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: body.len() as u64,
                sha256: Some(hex::encode(Sha256::digest(&body))),
            }],
        )
        .unwrap();
        let staging = root.join(staging_dir_name(&target));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        crate::fs_ops::write(staging.join("weights.bin"), &body[..4]).unwrap();
        crate::fs_ops::write(
            staging.join(MODEL_PARTIAL_INDEX),
            br#"{"version":1,"files":{"weights.bin":4}}"#,
        )
        .unwrap();
        let status = store.download(manifest.clone()).await.unwrap();
        assert!(status.ready);
        assert_eq!(
            crate::fs_ops::read(root.join("qwen3-asr-0.6b/weights.bin")).unwrap(),
            body
        );
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn ime_zipformer_is_listed_with_pinned_metadata_in_the_sherpa_channel() {
        let root =
            std::env::temp_dir().join(format!("openless-model-catalog-{}", uuid::Uuid::new_v4()));
        let calls = Arc::new(AtomicUsize::new(0));
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(FakeTransport {
                calls: Arc::clone(&calls),
                body: Vec::new(),
                ignore_range: false,
            }),
        );
        let target = crate::ime_offline_asr::default_target();
        let models = store.list_models(LocalAsrRuntime::SherpaOnnx).unwrap();
        let model = models.iter().find(|model| model.target == target).unwrap();
        assert_eq!(model.family, "zipformer");
        assert_eq!(model.mode.as_deref(), Some("online"));
        assert_eq!(model.languages, ["zh"]);
        assert_eq!(model.size_bytes, Some(30_975_688));
        assert!(!model.installed);
        assert!(models
            .iter()
            .any(|m| m.target.model_id() == "zipformer-bilingual-zh-en-streaming"));
        assert_eq!(
            store.model_dir(&target).unwrap(),
            root.join("sherpa-onnx").join(target.model_id())
        );
        for (mirror, origin) in [
            (LocalAsrMirror::Huggingface, "https://huggingface.co/"),
            (LocalAsrMirror::HfMirror, "https://hf-mirror.com/"),
        ] {
            let info = store.remote_info(target.clone(), mirror).await.unwrap();
            assert_eq!(Some(info.total_bytes), model.size_bytes);
            assert_eq!(info.files.len(), 4);
            for file in info.files {
                assert!(file.path.starts_with(origin));
                assert!(file
                    .path
                    .contains("/resolve/204ad334e2e683fd295359930cc16fc0432a23ac/"));
                assert!(file.path.ends_with(file.local_path.as_deref().unwrap()));
                assert_eq!(hex::decode(file.sha256.unwrap()).unwrap().len(), 32);
            }
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn ime_prepare_verifies_the_shared_pinned_installation() {
        use crate::ime_offline_asr::{default_target, VerifiedPackage};

        let root =
            std::env::temp_dir().join(format!("openless-ime-model-{}", uuid::Uuid::new_v4()));
        let body = b"good".to_vec();
        let target = default_target();
        let mut entry = ModelCatalog::standard()
            .find(target.runtime, target.model_id())
            .unwrap()
            .clone();
        entry.selector = ModelFileSelector::Pinned(vec![ModelFile {
            path: "tokens.txt".into(),
            url: "https://example.test/tokens.txt".into(),
            size_bytes: body.len() as u64,
            sha256: Some(hex::encode(Sha256::digest(&body))),
        }]);
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(FakeTransport {
                calls: Arc::new(AtomicUsize::new(0)),
                body,
                ignore_range: false,
            }),
        )
        .with_test_catalog(vec![entry]);
        assert!(VerifiedPackage::open(&store).is_err());
        let status = store
            .download_target(target.clone(), LocalAsrMirror::Huggingface)
            .await
            .unwrap();
        assert!(status.ready);
        assert!(store.is_installed(&target).unwrap());
        let directory = store.model_dir(&target).unwrap();
        assert_eq!(
            VerifiedPackage::open(&store).unwrap().directory(),
            directory
        );
        crate::fs_ops::write(directory.join("tokens.txt"), b"evil").unwrap();
        assert!(VerifiedPackage::open(&store).is_err());
        store.delete_model(&target).unwrap();
        assert!(!store.is_installed(&target).unwrap());
        assert!(VerifiedPackage::open(&store).is_err());
        crate::fs_ops::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paraformer_catalog_and_bundle_contract() {
        let catalog = ModelCatalog::standard();
        let id = "paraformer-zh-en-small-int4-b64";
        let entry = catalog.find(LocalAsrRuntime::SherpaOnnx, id).unwrap();
        assert_eq!(entry.family, "paraformer");
        assert_eq!(entry.mode, "offline");
        assert_eq!(entry.languages, ["zh", "en"]);
        assert!(catalog
            .find(LocalAsrRuntime::SherpaOnnx, SHERPA_ZIPFORMER_ZH_14M_ID)
            .is_some());
        let ModelFileSelector::Pinned(files) = &entry.selector else {
            panic!("pinned bundle")
        };
        assert_eq!(files.iter().map(|f| f.size_bytes).sum::<u64>(), 43_236_849);
        assert_eq!(files[0].path, "model.int4-b64.onnx");
        assert_eq!(
            files[0].sha256.as_deref(),
            Some("6236d6b3e7a45fa11f6c5e920ef2b869d8e2b4eab0e1f0d2fe408d95baaf0660")
        );
        assert_eq!(files[1].path, "tokens.txt");
        assert_eq!(
            files[1].sha256.as_deref(),
            Some("4b2d964e18b9cf139b473003b6698fb2ed9a2a5ec55b93daa677b28f578897aa")
        );
        let root = std::env::temp_dir().join(format!("paraformer-bundle-{}", uuid::Uuid::new_v4()));
        let calls = Arc::new(AtomicUsize::new(0));
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.join("models")).unwrap(),
            Arc::new(FakeTransport {
                calls: calls.clone(),
                body: Vec::new(),
                ignore_range: false,
            }),
        );
        assert_eq!(
            store.model_dir(&entry.target).unwrap(),
            root.join("models/sherpa-onnx").join(id)
        );
        let bundle = root.join("bundle");
        crate::fs_ops::create_dir_all(&bundle).unwrap();
        for file in files {
            crate::fs_ops::write(bundle.join(&file.path), b"corrupt").unwrap();
        }
        assert!(store.seed_bundled_model(id, &bundle).is_err());
        assert!(!store.model_dir(&entry.target).unwrap().exists());
        let mut fixture = entry.clone();
        let ModelFileSelector::Pinned(files) = &mut fixture.selector else {
            unreachable!()
        };
        for file in files {
            file.size_bytes = 4;
            file.sha256 = Some(hex::encode(Sha256::digest(b"good")));
            crate::fs_ops::write(bundle.join(&file.path), b"good").unwrap();
        }
        let store = store.with_test_catalog(vec![fixture]);
        let directory = store.seed_bundled_model(id, &bundle).unwrap();
        assert_eq!(
            store.verified_pinned_model_dir(&entry.target).unwrap(),
            directory
        );
        assert_eq!(store.seed_bundled_model(id, &bundle).unwrap(), directory);
        crate::fs_ops::write(directory.join("tokens.txt"), b"evil").unwrap();
        assert!(store.verified_pinned_model_dir(&entry.target).is_err());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        crate::fs_ops::remove_dir_all(root).unwrap();
    }

    #[test]
    fn seed_bundle_validates_atomically_and_reuses_registered_files() {
        let root =
            std::env::temp_dir().join(format!("openless-model-bundle-{}", uuid::Uuid::new_v4()));
        let bundle = root.join("bundle");
        crate::fs_ops::create_dir_all(&bundle).unwrap();
        let target = crate::ime_offline_asr::default_target();
        let mut entry = ModelCatalog::standard()
            .find(target.runtime, target.model_id())
            .unwrap()
            .clone();
        let paths = ["tokens.txt", "nested/encoder.onnx"];
        entry.selector = ModelFileSelector::Pinned(
            paths
                .iter()
                .map(|path| ModelFile {
                    path: (*path).into(),
                    url: format!("https://example.test/{path}"),
                    size_bytes: 4,
                    sha256: Some(hex::encode(Sha256::digest(b"good"))),
                })
                .collect(),
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.join("models")).unwrap(),
            Arc::new(FakeTransport {
                calls: calls.clone(),
                body: Vec::new(),
                ignore_range: false,
            }),
        )
        .with_test_catalog(vec![entry]);
        let seed = || store.seed_bundled_model(target.model_id(), &bundle);
        crate::fs_ops::write(bundle.join(paths[0]), b"good").unwrap();
        crate::fs_ops::create_dir(bundle.join("nested")).unwrap();
        crate::fs_ops::write(bundle.join(paths[1]), b"evil").unwrap();
        assert!(seed().is_err());
        assert!(!store.model_dir(&target).unwrap().exists());
        crate::fs_ops::write(bundle.join(paths[1]), b"good").unwrap();
        let directory = seed().unwrap();
        assert!(store.is_installed(&target).unwrap());
        assert_eq!(store.verified_pinned_model_dir(&target).unwrap(), directory);
        crate::fs_ops::remove_dir_all(&bundle).unwrap();
        crate::fs_ops::remove_file(directory.join(MODEL_READY_SENTINEL)).unwrap();
        assert_eq!(seed().unwrap(), directory); // adopt existing files without a bundle
        assert_eq!(seed().unwrap(), directory); // idempotent once marked ready
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        crate::fs_ops::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn sherpa_download_creates_runtime_parent_before_commit() {
        let root = std::env::temp_dir().join(format!(
            "openless-sherpa-model-store-{}",
            uuid::Uuid::new_v4()
        ));
        let body = b"0123456789".to_vec();
        let transport = Arc::new(FakeTransport {
            calls: Arc::new(AtomicUsize::new(0)),
            body: body.clone(),
            ignore_range: false,
        });
        let mut config = ModelStoreConfig::new(root.clone()).unwrap();
        config.chunk_size_bytes = 4;
        let store = ModelStore::with_transport(config, transport);
        let target =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "sense-voice-small-zh").unwrap();
        let manifest = ModelManifest::new(
            target,
            "org/demo",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: body.len() as u64,
                sha256: Some(hex::encode(Sha256::digest(&body))),
            }],
        )
        .unwrap();

        let result = store.download(manifest).await;

        assert!(result.is_ok(), "Sherpa model download failed: {result:?}");
        assert!(root
            .join("sherpa-onnx/sense-voice-small-zh/weights.bin")
            .is_file());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn model_list_restores_trusted_partial_bytes_and_cleans_bad_indexes() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-list-partial-{}",
            uuid::Uuid::new_v4()
        ));
        let store = ModelStore::new(ModelStoreConfig::new(root.clone()).unwrap()).unwrap();
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b").unwrap();
        let staging = root.join(staging_dir_name(&target));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        crate::fs_ops::write(staging.join("weights.bin"), b"1234").unwrap();
        crate::fs_ops::write(
            staging.join(MODEL_PARTIAL_INDEX),
            br#"{"version":1,"files":{"weights.bin":4}}"#,
        )
        .unwrap();

        let models = store.list_models(LocalAsrRuntime::Generic).unwrap();
        assert_eq!(
            models
                .iter()
                .find(|model| model.target == target)
                .unwrap()
                .downloaded_bytes,
            4
        );
        let manifest = ModelManifest::new(
            target.clone(),
            "org/demo",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: 8,
                sha256: None,
            }],
        )
        .unwrap();
        assert_eq!(store.status(&manifest).unwrap().downloaded_bytes, 4);

        crate::fs_ops::write(
            staging.join(MODEL_PARTIAL_INDEX),
            br#"{"version":1,"files":{"../escape":4}}"#,
        )
        .unwrap();
        let models = store.list_models(LocalAsrRuntime::Generic).unwrap();
        assert_eq!(
            models
                .iter()
                .find(|model| model.target == target)
                .unwrap()
                .downloaded_bytes,
            0
        );
        assert!(!staging.exists());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn model_card_falls_back_to_the_first_useful_readme_paragraph() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-card-readme-{}",
            uuid::Uuid::new_v4()
        ));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(ModelCardTransport {
                calls: Arc::clone(&calls),
            }),
        );

        let card = store
            .fetch_hf_model_card(
                "qwen3-asr-0.6b",
                "Qwen/Qwen3-ASR-0.6B",
                "https://huggingface.co",
            )
            .await
            .unwrap();

        assert_eq!(card.downloads, 7);
        assert_eq!(card.likes, 3);
        assert_eq!(card.description, "The first useful paragraph.");
        assert_eq!(calls.lock().unwrap().len(), 2);
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancellation_during_the_final_range_never_commits_ready() {
        let root =
            std::env::temp_dir().join(format!("openless-model-cancel-{}", uuid::Uuid::new_v4()));
        let body = b"0123".to_vec();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let store = Arc::new(ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(BlockingTransport {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
                body: body.clone(),
            }),
        ));
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-1.7b").unwrap();
        let manifest = ModelManifest::new(
            target.clone(),
            "org/cancelled",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: body.len() as u64,
                sha256: Some(hex::encode(Sha256::digest(&body))),
            }],
        )
        .unwrap();
        let task = tokio::spawn({
            let store = Arc::clone(&store);
            async move { store.download(manifest).await }
        });
        entered.notified().await;
        assert!(store.cancel_download(&target).unwrap());
        release.add_permits(1);
        assert_eq!(
            task.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert!(!root
            .join("qwen3-asr-1.7b")
            .join(MODEL_READY_SENTINEL)
            .exists());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancel_all_waits_until_active_downloads_reach_terminal_state() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-cancel-all-{}",
            uuid::Uuid::new_v4()
        ));
        let body = b"0123".to_vec();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let store = Arc::new(ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(BlockingTransport {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
                body: body.clone(),
            }),
        ));
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b").unwrap();
        let manifest = ModelManifest::new(
            target,
            "fixture",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: body.len() as u64,
                sha256: None,
            }],
        )
        .unwrap();
        let download = tokio::spawn({
            let store = Arc::clone(&store);
            async move { store.download(manifest).await }
        });
        entered.notified().await;
        let cancel = tokio::spawn({
            let store = Arc::clone(&store);
            async move { store.cancel_all_downloads_and_wait().await }
        });
        cancel.await.unwrap().unwrap();
        assert_eq!(
            download.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancellation_covers_the_manifest_request_before_file_downloads_start() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-manifest-cancel-{}",
            uuid::Uuid::new_v4()
        ));
        let entered = Arc::new(tokio::sync::Notify::new());
        let store = Arc::new(ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(BlockingMetadataTransport {
                entered: Arc::clone(&entered),
            }),
        ));
        let progress = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&progress);
        store.set_progress_sink(Arc::new(move |event| {
            captured.lock().unwrap().push(event);
        }));
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-small").unwrap();
        let download = tokio::spawn({
            let store = Arc::clone(&store);
            let target = target.clone();
            async move {
                store
                    .download_target(target, crate::LocalAsrMirror::Huggingface)
                    .await
            }
        });
        entered.notified().await;

        assert!(store.cancel_download(&target).unwrap());
        assert_eq!(
            download.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        let terminal = progress.lock().unwrap().last().cloned().unwrap();
        assert_eq!(terminal.phase, ModelDownloadPhase::Cancelled);
        assert_eq!(terminal.runtime, LocalAsrRuntime::Generic);
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn corrupt_partial_index_cleans_untrusted_staging_state() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-corrupt-partial-{}",
            uuid::Uuid::new_v4()
        ));
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "qwen3-asr-0.6b").unwrap();
        let staging = root.join(staging_dir_name(&target));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        crate::fs_ops::write(staging.join("weights.bin"), b"12").unwrap();
        crate::fs_ops::write(
            staging.join(MODEL_PARTIAL_INDEX),
            br#"{"version":1,"files":{"weights.bin":3}}"#,
        )
        .unwrap();
        let manifest = ModelManifest::new(
            target,
            "org/demo",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: 4,
                sha256: None,
            }],
        )
        .unwrap();

        let partial = restore_partial_index(&staging, &manifest).unwrap();
        assert!(partial.files.is_empty());
        assert!(!staging.join("weights.bin").exists());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[tokio::test]
    async fn checksum_failure_never_commits_the_model() {
        let root =
            std::env::temp_dir().join(format!("openless-model-checksum-{}", uuid::Uuid::new_v4()));
        let body = b"wrong".to_vec();
        let store = ModelStore::with_transport(
            ModelStoreConfig::new(root.clone()).unwrap(),
            Arc::new(FakeTransport {
                calls: Arc::new(AtomicUsize::new(0)),
                body: body.clone(),
                ignore_range: false,
            }),
        );
        let progress = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&progress);
        store.set_progress_sink(Arc::new(move |event| {
            captured.lock().unwrap().push(event);
        }));
        let target = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-base").unwrap();
        let manifest = ModelManifest::new(
            target,
            "org/checksum",
            vec![ModelFile {
                path: "weights.bin".into(),
                url: "https://example.test/weights.bin".into(),
                size_bytes: body.len() as u64,
                sha256: Some("0".repeat(64)),
            }],
        )
        .unwrap();

        assert!(store
            .download(manifest)
            .await
            .unwrap_err()
            .message
            .contains("checksum"));
        assert!(!root.join("whisper-base").exists());
        let terminal = progress.lock().unwrap().last().cloned().unwrap();
        assert_eq!(terminal.phase, ModelDownloadPhase::Failed);
        assert!(terminal.error.unwrap().contains("checksum"));
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn legacy_migration_merges_missing_files_and_preserves_destination() {
        let root =
            std::env::temp_dir().join(format!("openless-model-migrate-{}", uuid::Uuid::new_v4()));
        let current = root.join("current");
        let legacy = root.join("legacy");
        crate::fs_ops::create_dir_all(current.join("whisper-base")).unwrap();
        crate::fs_ops::create_dir_all(legacy.join("whisper-base")).unwrap();
        crate::fs_ops::write(current.join("whisper-base/conflict.bin"), b"current").unwrap();
        crate::fs_ops::write(legacy.join("whisper-base/conflict.bin"), b"legacy").unwrap();
        crate::fs_ops::write(legacy.join("whisper-base/ggml-base.bin"), b"missing").unwrap();
        crate::fs_ops::write(legacy.join("whisper-base/.openless-asr-ready"), b"ready").unwrap();
        let store = ModelStore::new(ModelStoreConfig::new(current.clone()).unwrap()).unwrap();

        store.migrate_legacy_root(&legacy).unwrap();

        assert_eq!(
            crate::fs_ops::read(current.join("whisper-base/conflict.bin")).unwrap(),
            b"current"
        );
        assert_eq!(
            crate::fs_ops::read(current.join("whisper-base/ggml-base.bin")).unwrap(),
            b"missing"
        );
        assert!(current
            .join("whisper-base")
            .join(MODEL_READY_SENTINEL)
            .is_file());
        assert!(legacy.join("whisper-base/conflict.bin").is_file());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn archive_extraction_rejects_parent_paths() {
        let root =
            std::env::temp_dir().join(format!("openless-model-archive-{}", uuid::Uuid::new_v4()));
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        archive
            .start_file("../escape", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"escape").unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        assert!(extract_archive_safely(&bytes, &root, 1024).is_err());
        assert!(!root.with_file_name("escape").exists());
    }

    #[test]
    fn tar_archive_requires_declared_root_and_manifest_paths() {
        let staging =
            std::env::temp_dir().join(format!("openless-model-tar-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        let encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        let mut archive = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o600);
        header.set_cksum();
        archive
            .append_data(&mut header, "fixture/model.onnx", &b"model"[..])
            .unwrap();
        let encoder = archive.into_inner().unwrap();
        let bytes = encoder.finish().unwrap();
        crate::fs_ops::write(staging.join("model.tar.bz2"), bytes).unwrap();
        let spec = ModelArchiveSpec {
            file_path: "model.tar.bz2".into(),
            root_dir: "fixture".into(),
            required_paths: vec!["model.onnx".into()],
        };

        expand_tar_bz2_archive(&staging, &spec, 1024, 2048).unwrap();

        assert_eq!(
            crate::fs_ops::read(staging.join("model.onnx")).unwrap(),
            b"model"
        );
        assert!(!staging.join("model.tar.bz2").exists());
        let _ = crate::fs_ops::remove_dir_all(staging);
    }

    #[test]
    fn tar_archive_accepts_legacy_qwen_tokenizer_files() {
        let staging = std::env::temp_dir().join(format!(
            "openless-model-tar-tokenizer-{}",
            uuid::Uuid::new_v4()
        ));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        let encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        let mut archive = tar::Builder::new(encoder);
        for (path, bytes) in [
            ("fixture/tokenizer/vocab.json", &b"vocab"[..]),
            ("fixture/tokenizer/merges.txt", &b"merges"[..]),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o600);
            header.set_cksum();
            archive.append_data(&mut header, path, bytes).unwrap();
        }
        let encoder = archive.into_inner().unwrap();
        crate::fs_ops::write(staging.join("model.tar.bz2"), encoder.finish().unwrap()).unwrap();
        let spec = ModelArchiveSpec {
            file_path: "model.tar.bz2".into(),
            root_dir: "fixture".into(),
            required_paths: vec!["tokenizer/tokenizer.json".into()],
        };

        expand_tar_bz2_archive(&staging, &spec, 1024, 2048).unwrap();

        assert!(staging.join("tokenizer/vocab.json").is_file());
        assert!(staging.join("tokenizer/merges.txt").is_file());
        let _ = crate::fs_ops::remove_dir_all(staging);
    }

    #[test]
    fn model_directories_are_scoped_by_runtime() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-runtime-scope-{}",
            uuid::Uuid::new_v4()
        ));
        let store = ModelStore::new(ModelStoreConfig::new(root.clone()).unwrap()).unwrap();
        let generic = LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-small").unwrap();
        let foundry = LocalAsrTarget::parse(LocalAsrRuntime::Foundry, "whisper-small").unwrap();

        assert_eq!(
            store.model_dir(&generic).unwrap(),
            root.join("whisper-small")
        );
        assert_eq!(
            store.model_dir(&foundry).unwrap(),
            root.join("foundry-local")
        );
        assert_ne!(
            store.model_dir(&generic).unwrap(),
            store.model_dir(&foundry).unwrap()
        );
        assert!(store.delete_model(&foundry).is_err());
    }

    #[test]
    fn whisper_turbo_falls_back_to_q5_without_sharing_delete_state() {
        let root = std::env::temp_dir().join(format!(
            "openless-whisper-q5-fallback-{}",
            uuid::Uuid::new_v4()
        ));
        let store = ModelStore::new(ModelStoreConfig::new(root.clone()).unwrap()).unwrap();
        let turbo =
            LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-large-v3-turbo").unwrap();
        let q5 =
            LocalAsrTarget::parse(LocalAsrRuntime::Generic, "whisper-large-v3-turbo-q5").unwrap();
        let q5_dir = store.model_dir(&q5).unwrap();
        crate::fs_ops::create_dir_all(&q5_dir).unwrap();
        crate::fs_ops::write(q5_dir.join("ggml-large-v3-turbo-q5_0.bin"), b"q5").unwrap();
        crate::fs_ops::write(q5_dir.join(MODEL_READY_SENTINEL), b"ready").unwrap();

        assert!(store.is_installed(&turbo).unwrap());
        assert_eq!(store.runtime_model_dir(&turbo).unwrap(), q5_dir);
        store.delete_model(&turbo).unwrap();
        assert!(store.is_installed(&q5).unwrap());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn legacy_layout_migration_maps_qwen_sherpa_and_whisper_q5() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-layout-migrate-{}",
            uuid::Uuid::new_v4()
        ));
        let legacy = root.join("legacy");
        let current = root.join("current");
        crate::fs_ops::create_dir_all(legacy.join("qwen3-asr/qwen3-asr-0.6b")).unwrap();
        crate::fs_ops::write(
            legacy.join("qwen3-asr/qwen3-asr-0.6b/.openless-asr-ready"),
            b"ready",
        )
        .unwrap();
        crate::fs_ops::write(legacy.join("qwen3-asr/qwen3-asr-0.6b/config.json"), b"{}").unwrap();
        crate::fs_ops::create_dir_all(legacy.join("sherpa-onnx/sense-voice-small-zh")).unwrap();
        crate::fs_ops::write(
            legacy.join("sherpa-onnx/sense-voice-small-zh/model.int8.onnx"),
            b"model",
        )
        .unwrap();
        crate::fs_ops::write(
            legacy.join("sherpa-onnx/sense-voice-small-zh/tokens.txt"),
            b"tokens",
        )
        .unwrap();
        let qwen_sherpa_dir = legacy.join("sherpa-onnx/qwen3-asr-0.6b-int8");
        crate::fs_ops::create_dir_all(qwen_sherpa_dir.join("tokenizer")).unwrap();
        for path in [
            "conv_frontend.onnx",
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "tokenizer/vocab.json",
            "tokenizer/merges.txt",
        ] {
            crate::fs_ops::write(qwen_sherpa_dir.join(path), b"model").unwrap();
        }
        crate::fs_ops::create_dir_all(legacy.join("whisper-large-v3-turbo")).unwrap();
        crate::fs_ops::write(
            legacy.join("whisper-large-v3-turbo/ggml-large-v3-turbo-q5_0.bin"),
            b"q5",
        )
        .unwrap();
        let store = ModelStore::new(ModelStoreConfig::new(current.clone()).unwrap()).unwrap();
        let qwen_sherpa =
            LocalAsrTarget::parse(LocalAsrRuntime::SherpaOnnx, "qwen3-asr-0.6b-int8").unwrap();

        store.migrate_legacy_root(&legacy).unwrap();

        assert!(current
            .join("qwen3-asr-0.6b/.openless-model-ready")
            .is_file());
        assert!(current
            .join("sherpa-onnx/sense-voice-small-zh/model.int8.onnx")
            .is_file());
        assert!(current
            .join("sherpa-onnx/sense-voice-small-zh/.openless-model-ready")
            .is_file());
        assert!(store.is_installed(&qwen_sherpa).unwrap());
        assert_eq!(
            crate::fs_ops::read(
                current.join("whisper-large-v3-turbo-q5/ggml-large-v3-turbo-q5_0.bin")
            )
            .unwrap(),
            b"q5"
        );
        assert!(!legacy.join("qwen3-asr/qwen3-asr-0.6b").exists());
        assert!(!legacy.join("sherpa-onnx/sense-voice-small-zh").exists());
        assert!(!qwen_sherpa_dir.exists());
        assert!(!legacy
            .join("whisper-large-v3-turbo/ggml-large-v3-turbo-q5_0.bin")
            .exists());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn legacy_layout_migration_runs_in_place_for_the_default_root() {
        let root = std::env::temp_dir().join(format!(
            "openless-model-layout-in-place-{}",
            uuid::Uuid::new_v4()
        ));
        let source = root.join("qwen3-asr/qwen3-asr-0.6b");
        crate::fs_ops::create_dir_all(&source).unwrap();
        crate::fs_ops::write(source.join("config.json"), b"{}").unwrap();
        crate::fs_ops::write(source.join(".ready"), b"ready").unwrap();
        crate::fs_ops::create_dir_all(root.join("whisper-small")).unwrap();
        crate::fs_ops::write(root.join("whisper-small/.openless-model-ready"), b"ready").unwrap();
        let store = ModelStore::new(ModelStoreConfig::new(root.clone()).unwrap()).unwrap();

        store.migrate_legacy_root(&root).unwrap();

        assert!(root.join("qwen3-asr-0.6b/config.json").is_file());
        assert!(root.join("qwen3-asr-0.6b/.openless-model-ready").is_file());
        assert!(!source.exists());
        assert!(!root.join("whisper-small").exists());
        let _ = crate::fs_ops::remove_dir_all(root);
    }

    #[test]
    fn tar_archive_required_file_cannot_be_a_directory() {
        let staging = std::env::temp_dir().join(format!(
            "openless-model-tar-directory-{}",
            uuid::Uuid::new_v4()
        ));
        crate::fs_ops::create_dir_all(&staging).unwrap();
        let encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        let mut archive = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        archive
            .append_data(&mut header, "fixture/model.onnx/", std::io::empty())
            .unwrap();
        let encoder = archive.into_inner().unwrap();
        let bytes = encoder.finish().unwrap();
        crate::fs_ops::write(staging.join("model.tar.bz2"), bytes).unwrap();
        let spec = ModelArchiveSpec {
            file_path: "model.tar.bz2".into(),
            root_dir: "fixture".into(),
            required_paths: vec!["model.onnx".into()],
        };

        assert!(expand_tar_bz2_archive(&staging, &spec, 1024, 2048).is_err());
        let _ = crate::fs_ops::remove_dir_all(staging);
    }

    #[test]
    fn relocation_is_verified_and_old_root_is_removed_only_on_finish() {
        let base = std::env::temp_dir().join(format!(
            "openless-model-relocation-{}",
            uuid::Uuid::new_v4()
        ));
        let current = base.join("old/OpenLess/models");
        let next = base.join("new/OpenLess/models");
        crate::fs_ops::create_dir_all(current.join("whisper-base")).unwrap();
        crate::fs_ops::write(current.join("whisper-base/ggml-base.bin"), b"model").unwrap();
        let store = ModelStore::new(ModelStoreConfig::new(current.clone()).unwrap()).unwrap();

        store.relocate_root(next.clone()).unwrap();

        assert!(current.is_dir());
        assert_eq!(
            crate::fs_ops::read(next.join("whisper-base/ggml-base.bin")).unwrap(),
            b"model"
        );
        assert!(next.join(MODEL_RELOCATION_JOURNAL).is_file());
        drop(store);
        let _resumed = ModelStore::new(ModelStoreConfig::new(next.clone()).unwrap()).unwrap();
        assert!(!current.exists());
        assert!(!next.join(MODEL_RELOCATION_JOURNAL).exists());
        let _ = crate::fs_ops::remove_dir_all(base);
    }

    #[test]
    fn relocation_rejects_conflicting_destination_files() {
        let base = std::env::temp_dir().join(format!(
            "openless-model-relocation-conflict-{}",
            uuid::Uuid::new_v4()
        ));
        let current = base.join("old/OpenLess/models");
        let next = base.join("new/OpenLess/models");
        crate::fs_ops::create_dir_all(current.join("whisper-base")).unwrap();
        crate::fs_ops::create_dir_all(next.join("whisper-base")).unwrap();
        crate::fs_ops::write(current.join("whisper-base/ggml-base.bin"), b"source").unwrap();
        crate::fs_ops::write(next.join("whisper-base/ggml-base.bin"), b"target").unwrap();
        let store = ModelStore::new(ModelStoreConfig::new(current.clone()).unwrap()).unwrap();

        assert!(store.relocate_root(next.clone()).is_err());
        assert_eq!(store.models_root_dir(), current);
        assert!(!next.join(MODEL_RELOCATION_JOURNAL).exists());
        let _ = crate::fs_ops::remove_dir_all(base);
    }
}
