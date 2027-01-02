use super::*;
use serde_json::Value;

/// The host can cache this official repository manifest for offline browsing.
/// Pin the tree independently of the selected binary mirror.
pub const WHISPER_TREE: &str = "https://huggingface.co/api/models/ggerganov/whisper.cpp/tree/main";
pub(super) const QWEN_ROOT: &str = "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25";
// The ONNX runtime opens these files by name. Verify the complete set
// independently of the mutable local catalog before native inference.
// https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models
pub(super) const QWEN_FILES: &[(&str, &str)] = &[
    (
        "conv_frontend.onnx",
        "d22dc4423e0940e49884e903d2ea2f7e5567c14fc1aed97e4e26d6b8f208ef9e",
    ),
    (
        "decoder.int8.onnx",
        "4f6885be5959ae26af3089d38ee7972c5fafbeeb1cf8d5e76eab6d8b61ca5771",
    ),
    (
        "encoder.int8.onnx",
        "60748d3e6744a57c9c91e1b17424a6c2990567e8adceb0783940c03ed98fa9d9",
    ),
    (
        "tokenizer/merges.txt",
        "8831e4f1a044471340f7c0a83d7bd71306a5b867e95fd870f74d0c5308a904d5",
    ),
    (
        "tokenizer/tokenizer_config.json",
        "4942d005604266809309cabc9f4e9cb89ce855d59b14681fdc0e1cc62ea26c4c",
    ),
    (
        "tokenizer/vocab.json",
        "ca10d7e9fb3ed18575dd1e277a2579c16d108e32f27439684afa0e10b1440910",
    ),
];

pub(super) fn matches_qwen(files: &Checksums) -> bool {
    files.len() == QWEN_FILES.len()
        && QWEN_FILES
            .iter()
            .all(|(name, hash)| files.get(*name) == digest(hash).ok().as_ref())
}

/// Trusted release metadata. URLs are paired with mirrors in catalog order.
/// Each mirror must supply the same SHA-256 pinned bytes.
#[derive(Clone)]
pub struct Package {
    pub model: LocalModel,
    pub urls: Vec<String>,
    pub sha256: [u8; 32],
    pub payload: Payload,
}
#[derive(Clone)]
pub enum Payload {
    TarBz2 { required: Vec<String> },
    Whisper,
    SherpaQwen,
    SherpaZipformer,
}

fn digest(raw: &str) -> Result<[u8; 32], LocalModelError> {
    let text = raw.strip_prefix("sha256:").unwrap_or(raw);
    if text.len() != 64 || !text.is_ascii() {
        return Err(InvalidPackage);
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| InvalidPackage)?;
    }
    Ok(bytes)
}
fn mirror(id: &str, label: &str) -> ModelMirror {
    ModelMirror {
        id: ModelMirrorId(id.into()),
        label: label.into(),
    }
}
// The model publisher's immutable HF revision. Each file is verified again
// on acquisition, independently of the writable installation index.
pub(super) const ZIPFORMER_FILES: &[(&str, u64, &str)] = &[
    (
        "tokens.txt",
        56317,
        "a8e0e4ec53810e433789b54a5c0134a7eaa2ffca595a6334d54c00da858841d3",
    ),
    (
        "decoder-epoch-99-avg-1.onnx",
        13876452,
        "2e3b5ec371f8899ee6acd829fd753ba45772df57a91bdf37cde3136354e7db7d",
    ),
    (
        "joiner-epoch-99-avg-1.int8.onnx",
        3228404,
        "1ed689c5ed19dbaa725d9d191bb4822b5f4855a39e1ffd28cbc1f340d25b2ee0",
    ),
    (
        "encoder-epoch-99-avg-1.int8.onnx",
        181895032,
        "8fa764187a261844f859d7143ebaa563af5d10adfece4c18a8f414c88cba2a9b",
    ),
];
pub(super) fn zipformer_checksums() -> Checksums {
    ZIPFORMER_FILES
        .iter()
        .map(|(name, _, sha)| ((*name).into(), digest(sha).expect("pinned model digest")))
        .collect()
}
fn hf_mirrors() -> Vec<ModelMirror> {
    vec![
        mirror("huggingface", "Hugging Face"),
        mirror("hf-mirror", "HF Mirror"),
    ]
}

fn hf_urls(path: &str) -> Vec<String> {
    ["huggingface.co", "hf-mirror.com"]
        .map(|host| format!("https://{host}/{path}"))
        .into()
}

impl Package {
    /// Bilingual streaming recognizer, Apache-2.0. Install only on explicit request.
    pub fn sherpa_zipformer() -> Self {
        const VERSION: &str = "98590b7ed6443e77b714204da2757d75e1a642f4";
        Self {
            model: LocalModel {
                id: LocalModelId(WAKE_MODEL_ID.into()),
                family: "Zipformer".into(),
                name: "Zipformer · 中文 / English".into(),
                languages: vec![LanguageTag("zh".into()), LanguageTag("en".into())],
                version: VERSION.into(),
                download_size: Some(ZIPFORMER_FILES.iter().map(|(_, bytes, _)| bytes).sum()),
                mirrors: hf_mirrors(),
                installed: None,
            },
            urls: hf_urls(&format!(
                "csukuangfj/sherpa-onnx-streaming-zipformer-bilingual-zh-en-2023-02-20/resolve/{VERSION}"
            )),
            sha256: digest("74da28e94783bc484fe2ea7731e404af7648910df60cf35681e90bbbbd95248a")
                .expect("pinned package digest"),
            payload: Payload::SherpaZipformer,
        }
    }
    /// Only use allowlisted variants with Git LFS length and object digest.
    pub fn whisper_releases(tree: &[u8]) -> Result<Vec<Self>, LocalModelError> {
        let data: Value = serde_json::from_slice(tree).map_err(|_| InvalidPackage)?;
        let entries = data.as_array().ok_or(InvalidPackage)?;
        let mut packages = Vec::new();
        for (variant, file) in [
            ("base", "ggml-base.bin"),
            ("small", "ggml-small.bin"),
            ("medium", "ggml-medium.bin"),
            ("large-v3", "ggml-large-v3.bin"),
            ("large-v3-turbo", "ggml-large-v3-turbo.bin"),
            ("large-v3-turbo-q5", "ggml-large-v3-turbo-q5_0.bin"),
        ] {
            let mut matches = entries
                .iter()
                .filter(|entry| entry["path"] == file && entry["type"] == "file");
            let Some(entry) = matches.next() else {
                continue;
            };
            if matches.next().is_some() {
                return Err(InvalidPackage);
            }
            let lfs = &entry["lfs"];
            let oid = lfs["oid"].as_str().ok_or(InvalidPackage)?;
            let sha256 = digest(oid)?;
            let bytes = lfs["size"].as_u64().ok_or(InvalidPackage)?;
            let package = Self {
                model: LocalModel {
                    id: LocalModelId(format!("whisper-{variant}")),
                    family: "Whisper".into(),
                    name: format!("Whisper {variant}"),
                    version: oid.trim_start_matches("sha256:").to_owned(),
                    languages: vec![LanguageTag("multi".into())],
                    download_size: Some(bytes),
                    mirrors: hf_mirrors(),
                    installed: None,
                },
                urls: hf_urls(&format!("ggerganov/whisper.cpp/resolve/main/{file}")),
                sha256,
                payload: Payload::Whisper,
            };
            package::validate(&package)?;
            packages.push(package);
        }
        if packages.is_empty() {
            return Err(InvalidPackage);
        }
        Ok(packages)
    }
    /// Pinned upstream Sherpa release. The host supplies a compatible speech
    /// engine for the extracted ONNX weights and tokenizer.
    pub fn sherpa_qwen() -> Self {
        Self {
            model: LocalModel {
                id: LocalModelId("qwen3-asr-0.6b-int8".into()),
                family: "Qwen3-ASR".into(),
                name: "Qwen3-ASR 0.6B INT8".into(),
                version: "2026-03-25".into(),
                languages: vec![LanguageTag("multi".into())],
                download_size: Some(878_702_423),
                mirrors: vec![mirror("github-release", "GitHub Releases")],
                installed: None,
            },
            urls: vec![format!(
                "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/{QWEN_ROOT}.tar.bz2"
            )],
            sha256: digest("393f8a14e2f5fb96746aaab342997a40641001fbd5bf9592a080a8329178ee96")
                .expect("pinned release digest"),
            payload: Payload::SherpaQwen,
        }
    }
}
