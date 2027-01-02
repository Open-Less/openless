use super::*;
use serde_json::Value;

/// The host can cache this official repository manifest for offline browsing.
/// Pin the tree independently of the selected binary mirror.
pub const WHISPER_TREE: &str = "https://huggingface.co/api/models/ggerganov/whisper.cpp/tree/main";
pub(super) const QWEN_ROOT: &str = "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25";
pub(super) const QWEN_FILES: &[&str] = &[
    "conv_frontend.onnx",
    "encoder.int8.onnx",
    "decoder.int8.onnx",
];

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
impl Package {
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
                    name: format!("Whisper {variant}"),
                    version: oid.trim_start_matches("sha256:").to_owned(),
                    languages: vec![LanguageTag("multi".into())],
                    download_size: Some(bytes),
                    mirrors: vec![
                        mirror("huggingface", "Hugging Face"),
                        mirror("hf-mirror", "HF Mirror"),
                    ],
                    installed: None,
                },
                urls: ["huggingface.co", "hf-mirror.com"]
                    .map(|host| format!("https://{host}/ggerganov/whisper.cpp/resolve/main/{file}"))
                    .into(),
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
