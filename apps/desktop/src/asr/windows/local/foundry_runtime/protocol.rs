use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::FoundryCpuFallbackTerminalError;
use crate::asr::local::foundry::FoundryPrepareProgressPayload;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum FoundryExecutionDevice {
    Cpu,
    Gpu,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FoundryVariantDescriptor {
    pub id: String,
    pub version: u64,
    pub device: FoundryExecutionDevice,
}

impl FoundryVariantDescriptor {
    pub(super) fn new(
        id: impl Into<String>,
        version: u64,
        device: FoundryExecutionDevice,
    ) -> Self {
        Self {
            id: id.into(),
            version,
            device,
        }
    }
}

pub(super) fn select_cpu_variant_id(variants: &[FoundryVariantDescriptor]) -> Option<String> {
    variants
        .iter()
        .filter(|variant| variant.device == FoundryExecutionDevice::Cpu)
        .max_by(|left, right| {
            left.version
                .cmp(&right.version)
                .then_with(|| left.id.cmp(&right.id))
        })
        .map(|variant| variant.id.clone())
}

pub(super) fn is_cuda_cudnn_failure(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("cudnn_fe")
        || error.contains("cudnn_backend_api_failed")
        || error.contains("failed to initialize cudnn frontend")
        || error.contains("cudnn_engines_precompiled64_9.dll")
}

pub(super) fn is_cuda_fallback_candidate(
    device: FoundryExecutionDevice,
    execution_provider: Option<&str>,
    error: &str,
) -> bool {
    device == FoundryExecutionDevice::Gpu
        && execution_provider
            .is_some_and(|provider| provider.eq_ignore_ascii_case("CUDAExecutionProvider"))
        && is_cuda_cudnn_failure(error)
}

pub(super) fn model_display_label(alias: &str) -> String {
    alias.to_string()
}

pub(super) fn normalized_language_hint(language_hint: Option<&str>) -> Option<String> {
    language_hint
        .map(str::trim)
        .filter(|hint| !hint.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkerConfigPaths {
    pub app_data_dir: Option<PathBuf>,
    pub model_cache_dir: Option<PathBuf>,
    pub logs_dir: Option<PathBuf>,
    pub library_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DownloadedModelInfo {
    pub model_id: String,
    pub execution_provider: Option<String>,
    pub model_path: Option<PathBuf>,
    pub cache_hit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PreparedModelInfo {
    pub alias: String,
    pub model_id: String,
    pub device: FoundryExecutionDevice,
    pub execution_provider: Option<String>,
    pub cleared_primary_model_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub(super) enum WorkerRequest {
    DownloadModel {
        paths: WorkerConfigPaths,
        alias: String,
        preferred_model_id: Option<String>,
        force_cpu: bool,
    },
    LoadModel {
        paths: WorkerConfigPaths,
        alias: String,
        preferred_model_id: Option<String>,
        force_cpu: bool,
    },
    TranscribeChunk {
        expected_model_id: String,
        audio_path: String,
        language_hint: Option<String>,
    },
    ModelPath {
        paths: WorkerConfigPaths,
        alias: String,
    },
    DeleteModel {
        paths: WorkerConfigPaths,
        alias: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum WorkerProgress {
    Prepare(FoundryPrepareProgressPayload),
    DownloadingCpu,
    SelectedPrimary {
        alias: String,
        model_id: String,
        device: FoundryExecutionDevice,
        execution_provider: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum WorkerFailureKind {
    NotDownloaded,
    NoCpuVariant,
    CpuDownloadFailed,
    CpuLoadFailed,
    ModelNotLoaded,
    PrimaryLoadFailed,
    SdkError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkerFailure {
    pub kind: WorkerFailureKind,
    pub message: String,
    pub model_id: Option<String>,
    pub device: Option<FoundryExecutionDevice>,
    pub execution_provider: Option<String>,
    pub cleared_primary_model_id: Option<String>,
}

impl WorkerFailure {
    pub(super) fn simple(kind: WorkerFailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: redact_sensitive_paths(&message.into()),
            model_id: None,
            device: None,
            execution_provider: None,
            cleared_primary_model_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub(super) enum WorkerReply {
    Downloaded(DownloadedModelInfo),
    Prepared(PreparedModelInfo),
    Transcribed { text: String },
    ModelPath { path: PathBuf },
    Deleted,
    Error(WorkerFailure),
}

pub(super) fn sanitize_error(error: anyhow::Error) -> anyhow::Error {
    if let Some(terminal) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<FoundryCpuFallbackTerminalError>())
    {
        return anyhow::Error::new(FoundryCpuFallbackTerminalError {
            gpu_error: redact_sensitive_paths(&terminal.gpu_error),
            cpu_error: redact_sensitive_paths(&terminal.cpu_error),
        });
    }
    anyhow::anyhow!("{}", redact_sensitive_paths(&format!("{error:#}")))
}

pub(super) fn redact_sensitive_paths(input: &str) -> String {
    let mut roots = Vec::new();
    for var in [
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "HOME",
    ] {
        if let Ok(value) = std::env::var(var) {
            push_sensitive_root(&mut roots, &value);
        }
    }
    if let Some(temp) = std::env::temp_dir().to_str() {
        push_sensitive_root(&mut roots, temp);
    }
    roots.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    roots.dedup();
    redact_sensitive_paths_with_roots(input, &roots)
}

fn push_sensitive_root(roots: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    if trimmed.len() < 3 {
        return;
    }
    roots.push(trimmed.to_string());
    let forward = trimmed.replace('\\', "/");
    if forward != trimmed {
        roots.push(forward);
    }
}

pub(super) fn redact_sensitive_paths_with_roots(input: &str, roots: &[String]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < input.len() {
        let rest = &input[i..];

        if is_path_boundary_before(input, i)
            && (starts_with_ascii_ci(rest, "https://") || starts_with_ascii_ci(rest, "http://"))
        {
            let end = consume_url_token(input, i);
            out.push_str(&input[i..end]);
            i = end;
            continue;
        }

        if is_path_boundary_before(input, i) {
            let quote = opening_quote_before(input, i);
            if let Some(root_len) = match_known_root(rest, roots) {
                let end = consume_path_tail(input, i + root_len, quote);
                out.push_str("<path>");
                i = end;
                continue;
            }
            if starts_with_ascii_ci(rest, "file://") {
                let end = consume_path_tail(input, i + "file://".len(), quote);
                out.push_str("<path>");
                i = end;
                continue;
            }
            if let Some(prefix_len) = match_windows_unc_or_device_prefix(rest) {
                let end = consume_path_tail(input, i + prefix_len, quote);
                out.push_str("<path>");
                i = end;
                continue;
            }
            if match_windows_drive_prefix(rest) {
                let end = consume_path_tail(input, i + 3, quote);
                out.push_str("<path>");
                i = end;
                continue;
            }
            if let Some(prefix_len) = match_unix_sensitive_prefix(rest) {
                let end = consume_path_tail(input, i + prefix_len, quote);
                out.push_str("<path>");
                i = end;
                continue;
            }
        }

        let ch = rest.chars().next().expect("non-empty UTF-8 slice");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn is_path_boundary_before(s: &str, byte_idx: usize) -> bool {
    if byte_idx == 0 {
        return true;
    }
    s[..byte_idx].chars().next_back().is_none_or(|ch| {
        ch.is_whitespace()
            || matches!(
                ch,
                '"' | '\'' | '(' | '[' | '{' | '<' | '=' | ':' | ',' | ';'
            )
    })
}

fn opening_quote_before(s: &str, byte_idx: usize) -> Option<char> {
    if byte_idx == 0 {
        return None;
    }
    match s[..byte_idx].chars().next_back() {
        Some('"') => Some('"'),
        Some('\'') => Some('\''),
        _ => None,
    }
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

fn consume_url_token(s: &str, start: usize) -> usize {
    let mut end = start;
    for (offset, ch) in s[start..].char_indices() {
        if ch.is_whitespace() || matches!(ch, '"' | '\'' | ')' | ']' | '}' | '>' | ',' | ';') {
            break;
        }
        end = start + offset + ch.len_utf8();
    }
    end
}

fn match_known_root(rest: &str, roots: &[String]) -> Option<usize> {
    for root in roots {
        if root.len() > rest.len() || !rest.is_char_boundary(root.len()) {
            continue;
        }
        let matches = if is_windows_style_root(root) {
            rest[..root.len()].eq_ignore_ascii_case(root)
        } else {
            &rest[..root.len()] == root.as_str()
        };
        if !matches {
            continue;
        }
        let after = &rest[root.len()..];
        let next_ok = after.chars().next().is_none_or(|ch| {
            matches!(
                ch,
                '\\' | '/' | '"' | '\'' | ')' | ']' | '}' | '>' | ',' | ';' | ':'
            ) || ch.is_whitespace()
        });
        if next_ok {
            return Some(root.len());
        }
    }
    None
}

fn is_windows_style_root(root: &str) -> bool {
    match_windows_drive_prefix(root) || root.starts_with("\\\\")
}

fn match_windows_drive_prefix(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn match_windows_unc_or_device_prefix(rest: &str) -> Option<usize> {
    if rest.starts_with(r"\\?\") || rest.starts_with(r"\\.\") {
        return Some(4);
    }
    if let Some(after_slashes) = rest.strip_prefix(r"\\") {
        let first = after_slashes.chars().next()?;
        if first.is_ascii_alphanumeric() || matches!(first, '_' | '-' | '.') {
            return Some(2);
        }
    }
    None
}

fn match_unix_sensitive_prefix(rest: &str) -> Option<usize> {
    const PREFIXES: &[&str] = &[
        "/Users/",
        "/home/",
        "/tmp/",
        "/var/",
        "/private/",
        "/Volumes/",
        "/root/",
    ];
    PREFIXES
        .iter()
        .find(|&&prefix| rest.starts_with(prefix))
        .map(|prefix| prefix.len())
}

fn starts_new_path_token(token: &str) -> bool {
    starts_with_ascii_ci(token, "https://")
        || starts_with_ascii_ci(token, "http://")
        || starts_with_ascii_ci(token, "file://")
        || match_windows_drive_prefix(token)
        || match_windows_unc_or_device_prefix(token).is_some()
        || match_unix_sensitive_prefix(token).is_some()
}

fn is_hard_path_delimiter(ch: char) -> bool {
    matches!(ch, '\r' | '\n' | '"' | '\'' | ')' | ']' | '}' | '>' | ',' | ';')
}

fn consume_path_tail(s: &str, start: usize, opening_quote: Option<char>) -> usize {
    if let Some(quote) = opening_quote {
        let mut end = start;
        for (offset, ch) in s[start..].char_indices() {
            if ch == quote || matches!(ch, '\r' | '\n') {
                break;
            }
            end = start + offset + ch.len_utf8();
        }
        return end;
    }

    let mut pos = start;
    loop {
        pos = consume_unquoted_path_segment(s, pos);
        if !s[pos..].starts_with(' ') {
            break;
        }
        let after_space = pos + 1;
        let next_end = consume_unquoted_path_segment(s, after_space);
        if next_end == after_space {
            break;
        }
        let next_segment = &s[after_space..next_end];
        if starts_new_path_token(next_segment) {
            break;
        }
        if next_segment.contains('\\') || next_segment.contains('/') {
            pos = next_end;
            continue;
        }
        break;
    }
    pos
}

fn consume_unquoted_path_segment(s: &str, start: usize) -> usize {
    let mut end = start;
    let slice = &s[start..];
    for (offset, ch) in slice.char_indices() {
        if ch.is_whitespace() || is_hard_path_delimiter(ch) {
            break;
        }
        if ch == ':' {
            let after_colon = &slice[offset + 1..];
            let continues_drive = after_colon.starts_with('\\') || after_colon.starts_with('/');
            if !continues_drive {
                break;
            }
        }
        end = start + offset + ch.len_utf8();
    }
    end
}
