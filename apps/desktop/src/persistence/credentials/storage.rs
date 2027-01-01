use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use super::accounts::write_account;
use super::schema::{clean_credentials, CredentialAccount, CredsRoot};

pub(super) const KEYRING_CREDENTIALS_ACCOUNT: &str = "credentials.v1";
pub(super) const KEYRING_CREDENTIALS_CHUNK_PREFIX: &str = "credentials.v1.chunk.";
pub(super) const KEYRING_SINGLE_CREDENTIALS_ACCOUNT: &str = "credentials.v2";
pub(super) const MACOS_LOCAL_SYNC_KEYS_FIELD: &str = "_macosLocalSyncKeys";

#[cfg(any(windows, test))]
pub(super) const KEYRING_CHUNK_MAX_UTF16_UNITS: usize = 1000;

pub(super) const MAX_CREDENTIAL_CHUNKS: usize = 4096;
const MAX_CREDENTIAL_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_CHUNK_GENERATION_LEN: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum VaultCommitFailure {
    #[error("credential vault write failed before commit")]
    Unchanged,
    #[error("credential vault commit result requires reconciliation")]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("credential payload could not be decoded")]
pub(super) struct CredentialPayloadDecodeError {
    code: &'static str,
}

impl CredentialPayloadDecodeError {
    pub(super) const fn new(code: &'static str) -> Self {
        Self { code }
    }

    pub(super) fn from_serde(error: &serde_json::Error) -> Self {
        Self {
            code: serde_json_error_code(error),
        }
    }

    pub(super) const fn code(self) -> &'static str {
        self.code
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct CredsChunkManifest {
    pub(super) openless_credentials_storage: String,
    pub(super) version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) generation: Option<String>,
    pub(super) chunks: usize,
}

pub(super) enum StorageHead {
    DirectPayload,
    Chunked(CredsChunkManifest),
}

pub(super) fn is_valid_chunk_generation(generation: &str) -> bool {
    !generation.is_empty()
        && generation.len() <= MAX_CHUNK_GENERATION_LEN
        && generation
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(super) fn classify_storage_head(json: &str) -> Result<StorageHead> {
    let value: Value = serde_json::from_str(json)
        .map_err(|error| CredentialPayloadDecodeError::from_serde(&error))?;
    let Some(object) = value.as_object() else {
        return Err(CredentialPayloadDecodeError::new("json_data").into());
    };
    if !object.contains_key("openless_credentials_storage") {
        return Ok(StorageHead::DirectPayload);
    }
    let manifest: CredsChunkManifest = serde_json::from_value(value)
        .map_err(|error| CredentialPayloadDecodeError::from_serde(&error))?;
    if manifest.openless_credentials_storage != "chunked"
        || manifest.version != 1
        || manifest.chunks == 0
        || manifest.chunks > MAX_CREDENTIAL_CHUNKS
        || manifest
            .generation
            .as_deref()
            .is_some_and(|generation| !is_valid_chunk_generation(generation))
    {
        return Err(CredentialPayloadDecodeError::new("invalid_chunk_manifest").into());
    }
    Ok(StorageHead::Chunked(manifest))
}

#[cfg(test)]
pub(super) fn read_chunk_manifest(json: &str) -> Option<CredsChunkManifest> {
    match classify_storage_head(json).ok()? {
        StorageHead::Chunked(manifest) => Some(manifest),
        StorageHead::DirectPayload => None,
    }
}

pub(super) fn chunk_account(generation: Option<&str>, index: usize) -> String {
    match generation {
        Some(gen) => format!("{KEYRING_CREDENTIALS_CHUNK_PREFIX}{gen}.{index}"),
        None => format!("{KEYRING_CREDENTIALS_CHUNK_PREFIX}{index}"),
    }
}

#[cfg(any(windows, test))]
pub(super) fn chunk_json_payload(json: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_units = 0usize;
    for ch in json.chars() {
        let units = ch.len_utf16();
        if !current.is_empty() && current_units + units > KEYRING_CHUNK_MAX_UTF16_UNITS {
            chunks.push(std::mem::take(&mut current));
            current_units = 0;
        }
        current.push(ch);
        current_units += units;
    }
    if !current.is_empty() || json.is_empty() {
        chunks.push(current);
    }
    chunks
}

pub(super) fn decode_single_credentials(json: &str) -> Result<CredsRoot> {
    let mut payload: Value = serde_json::from_str(json)
        .map_err(|error| CredentialPayloadDecodeError::from_serde(&error))?;
    let Some(object) = payload.as_object_mut() else {
        return Err(CredentialPayloadDecodeError::new("json_data").into());
    };
    if object.contains_key("openless_credentials_storage") {
        return Err(CredentialPayloadDecodeError::new("invalid_payload").into());
    }
    let has_version = object.get("version").and_then(Value::as_u64).is_some();
    let active_valid = object.get("active").is_none_or(Value::is_object);
    let providers_valid = object.get("providers").is_none_or(Value::is_object);
    let omni_valid = object.get("omni").is_none_or(Value::is_object);
    let marketplace_valid = object.get("marketplace").is_none_or(Value::is_object);
    if !(has_version && active_valid && providers_valid && omni_valid && marketplace_valid) {
        return Err(CredentialPayloadDecodeError::new("invalid_payload").into());
    }
    // macOS SingleItemVault owns `_macosLocalSyncKeys` in its outer envelope;
    // never let it enter CredsRoot's preserved unknown fields.
    object.remove(MACOS_LOCAL_SYNC_KEYS_FIELD);
    serde_json::from_value(payload)
        .map_err(|error| CredentialPayloadDecodeError::from_serde(&error).into())
}

#[cfg(any(windows, test))]
pub(super) fn save_chunked_credentials_with(
    json: &str,
    mut read: impl FnMut(&str) -> Result<Option<String>>,
    mut write: impl FnMut(&str, &str) -> Result<()>,
    mut delete: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    let previous_head =
        read(KEYRING_CREDENTIALS_ACCOUNT).map_err(|_| VaultCommitFailure::Unchanged)?;
    let previous = match previous_head.as_deref() {
        Some(head) => {
            match classify_storage_head(head).map_err(|_| VaultCommitFailure::Unchanged)? {
                StorageHead::Chunked(manifest) => Some(manifest),
                StorageHead::DirectPayload => {
                    decode_single_credentials(head).map_err(|_| VaultCommitFailure::Unchanged)?;
                    None
                }
            }
        }
        None => None,
    };
    decode_single_credentials(json).map_err(|_| VaultCommitFailure::Unchanged)?;

    let mut generation = uuid::Uuid::new_v4().to_string();
    if previous
        .as_ref()
        .and_then(|manifest| manifest.generation.as_deref())
        == Some(generation.as_str())
    {
        generation = uuid::Uuid::new_v4().to_string();
    }

    let chunks = chunk_json_payload(json);
    if chunks.is_empty() || chunks.len() > MAX_CREDENTIAL_CHUNKS {
        return Err(VaultCommitFailure::Unchanged.into());
    }
    let accounts = (0..chunks.len())
        .map(|index| chunk_account(Some(&generation), index))
        .collect::<Vec<_>>();
    let candidate = CredsChunkManifest {
        openless_credentials_storage: "chunked".into(),
        version: 1,
        generation: Some(generation.clone()),
        chunks: chunks.len(),
    };
    let candidate_head =
        serde_json::to_string(&candidate).map_err(|_| VaultCommitFailure::Unchanged)?;

    let prepared = (|| -> Result<()> {
        for (account, chunk) in accounts.iter().zip(&chunks) {
            write(account, chunk)?;
        }
        let mut recovered = Zeroizing::new(String::with_capacity(json.len()));
        for account in &accounts {
            let chunk = Zeroizing::new(read(account)?.ok_or(VaultCommitFailure::Unchanged)?);
            if recovered.len().saturating_add(chunk.len()) > json.len() {
                return Err(VaultCommitFailure::Unchanged.into());
            }
            recovered.push_str(&chunk);
        }
        if recovered.as_str() != json {
            return Err(VaultCommitFailure::Unchanged.into());
        }
        Ok(())
    })();
    if prepared.is_err() {
        for account in &accounts {
            let _ = delete(account);
        }
        return Err(VaultCommitFailure::Unchanged.into());
    }

    let _publication = write(KEYRING_CREDENTIALS_ACCOUNT, &candidate_head);
    match read(KEYRING_CREDENTIALS_ACCOUNT) {
        Ok(Some(head)) if head == candidate_head => {}
        Ok(head) if head == previous_head => {
            for account in &accounts {
                let _ = delete(account);
            }
            return Err(VaultCommitFailure::Unchanged.into());
        }
        _ => return Err(VaultCommitFailure::Unknown.into()),
    }

    if let Some(previous) = previous {
        if previous.generation.as_deref() != Some(generation.as_str()) {
            for index in 0..previous.chunks {
                let _ = delete(&chunk_account(previous.generation.as_deref(), index));
            }
        }
    }
    Ok(())
}

pub(super) fn load_keyring_credentials_with(
    mut read: impl FnMut(&str) -> Result<Option<String>>,
    mut write: impl FnMut(&str, &str) -> Result<()>,
    consolidate: bool,
    on_source: impl FnOnce(&'static str),
) -> Result<Option<CredsRoot>> {
    if consolidate {
        if let Some(json) = read(KEYRING_SINGLE_CREDENTIALS_ACCOUNT)? {
            let json = Zeroizing::new(json);
            on_source("credentials.v2 (single item)");
            return decode_single_credentials(&json).map(Some);
        }
    }
    let Some(json_or_manifest) = read(KEYRING_CREDENTIALS_ACCOUNT)? else {
        on_source("empty (no stored credentials)");
        return Ok(None);
    };
    let json_or_manifest = Zeroizing::new(json_or_manifest);

    let json = match classify_storage_head(&json_or_manifest)? {
        StorageHead::Chunked(manifest) => {
            on_source("credentials.v1 chunks");
            let mut assembled = Zeroizing::new(String::new());
            for index in 0..manifest.chunks {
                let account = chunk_account(manifest.generation.as_deref(), index);
                let chunk = Zeroizing::new(read(&account)?.ok_or_else(|| {
                    anyhow::anyhow!("missing system credential vault chunk {index}")
                })?);
                if assembled.len().saturating_add(chunk.len()) > MAX_CREDENTIAL_PAYLOAD_BYTES {
                    return Err(CredentialPayloadDecodeError::new("payload_too_large").into());
                }
                assembled.push_str(&chunk);
            }
            assembled
        }
        StorageHead::DirectPayload => {
            on_source("credentials.v1");
            json_or_manifest
        }
    };

    let root = decode_single_credentials(&json)?;
    if consolidate {
        if let Err(error) = write(KEYRING_SINGLE_CREDENTIALS_ACCOUNT, &json) {
            log::warn!(
                "[vault] single-item credential migration deferred code={}",
                sync_capture_read_error_code(&error)
            );
        }
    }
    Ok(Some(root))
}

pub(super) fn load_desktop_credentials_readonly_with(
    mut read: impl FnMut(&str) -> Result<Option<String>>,
    prefer_single: bool,
) -> Result<Option<CredsRoot>> {
    if prefer_single {
        if let Some(json) = read(KEYRING_SINGLE_CREDENTIALS_ACCOUNT)? {
            let json = Zeroizing::new(json);
            return decode_single_credentials(&json).map(Some);
        }
    }
    if let Some(root) = load_keyring_credentials_with(
        &mut read,
        |_, _| anyhow::bail!("read-only credential loading cannot consolidate"),
        false,
        |_| {},
    )? {
        return Ok(Some(root));
    }
    read_legacy_accounts_with(read)
}

pub(super) fn read_legacy_accounts_with(
    mut read: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<Option<CredsRoot>> {
    let mut root = CredsRoot::default();
    let mut found = false;
    for account in CredentialAccount::all() {
        if let Some(value) = read(account.keyring_account())? {
            found = true;
            write_account(&mut root, *account, Some(value));
        }
    }
    Ok(found.then(|| clean_credentials(&root)))
}

pub(super) fn read_legacy_credentials_file_checked(
    path: &Path,
) -> Result<Option<(CredsRoot, [u8; 32])>> {
    use sha2::{Digest, Sha256};
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    anyhow::ensure!(metadata.is_file() && metadata.len() <= MAX_CREDENTIAL_PAYLOAD_BYTES as u64,
        "unsafe legacy credential file");
    anyhow::ensure!(path.parent().is_some_and(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())),
        "unsafe legacy credential directory");
    match std::fs::read(path) {
        Ok(bytes) => {
            let bytes = Zeroizing::new(bytes);
            let json = std::str::from_utf8(&bytes).map_err(|error| {
                anyhow::Error::new(error).context("invalid legacy credential encoding")
            })?;
            let parsed = decode_single_credentials(json)?;
            anyhow::ensure!(
                serde_json::from_str::<Value>(json)?.get(MACOS_LOCAL_SYNC_KEYS_FIELD).is_none(),
                "unexpected device-specific credential material"
            );
            Ok(Some((parsed, Sha256::digest(&*bytes).into())))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            log::warn!(
                "[vault] read legacy credentials file failed code={}",
                sync_io_error_code(error.kind())
            );
            Err(anyhow::Error::new(error).context("read legacy credential source"))
        }
    }
}

pub(super) fn vault_account_kind(account: &str) -> &'static str {
    if account == KEYRING_SINGLE_CREDENTIALS_ACCOUNT {
        "credentials.v2"
    } else if account == KEYRING_CREDENTIALS_ACCOUNT {
        "credentials.v1"
    } else if account.starts_with(KEYRING_CREDENTIALS_CHUNK_PREFIX) {
        "credentials.v1.chunk"
    } else if account.starts_with("cloud-sync.e2ee.local.") {
        "legacy-local-sync-key"
    } else if matches!(
        account,
        "sync.device_seed" | "sync.dav_password" | "sync.session_token"
    ) {
        "sync-secret"
    } else {
        "legacy-credentials"
    }
}

pub(super) fn serde_json_error_code(error: &serde_json::Error) -> &'static str {
    use serde_json::error::Category;
    match error.classify() {
        Category::Io => error
            .io_error_kind()
            .map(sync_io_error_code)
            .unwrap_or("json_io"),
        Category::Syntax => "json_syntax",
        Category::Data => "json_data",
        Category::Eof => "json_eof",
    }
}

pub(super) fn sync_io_error_code(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::PermissionDenied => "io_permission_denied",
        ErrorKind::NotFound => "io_not_found",
        ErrorKind::InvalidData => "io_invalid_data",
        ErrorKind::InvalidInput => "io_invalid_input",
        ErrorKind::UnexpectedEof => "io_unexpected_eof",
        ErrorKind::TimedOut => "io_timed_out",
        ErrorKind::WouldBlock => "io_would_block",
        ErrorKind::Interrupted => "io_interrupted",
        _ => "io_other",
    }
}

pub(super) fn sync_keyring_error_code(
    cause: &(dyn std::error::Error + 'static),
) -> Option<&'static str> {
    if let Some(error) = cause.downcast_ref::<keyring::Error>() {
        return Some(match error {
            keyring::Error::NoStorageAccess(_) => "keyring_access_denied",
            keyring::Error::NoEntry => "keyring_no_entry",
            keyring::Error::BadEncoding(_) => "keyring_bad_encoding",
            keyring::Error::TooLong(_, _) => "keyring_attribute_too_long",
            keyring::Error::Invalid(_, _) => "keyring_invalid_attribute",
            keyring::Error::Ambiguous(_) => "keyring_ambiguous",
            keyring::Error::PlatformFailure(_) => "keyring_platform_failure",
            _ => "keyring_other",
        });
    }
    None
}

pub(super) fn sync_capture_read_error_code(error: &anyhow::Error) -> &'static str {
    let mut fallback = "native_store_failed";
    for cause in error.chain() {
        if let Some(code) = sync_keyring_error_code(cause) {
            if code != "keyring_platform_failure" {
                return code;
            }
            fallback = code;
        }
        if let Some(error) = cause.downcast_ref::<CredentialPayloadDecodeError>() {
            return error.code();
        }
        if let Some(error) = cause.downcast_ref::<serde_json::Error>() {
            return serde_json_error_code(error);
        }
        if let Some(error) = cause.downcast_ref::<std::io::Error>() {
            return sync_io_error_code(error.kind());
        }
        if cause.is::<std::str::Utf8Error>() || cause.is::<std::string::FromUtf8Error>() {
            return "invalid_utf8";
        }
        if let Some(failure) = cause.downcast_ref::<VaultCommitFailure>() {
            return match failure {
                VaultCommitFailure::Unchanged => "commit_unchanged",
                VaultCommitFailure::Unknown => "commit_unknown",
            };
        }
        if let Some(error) = cause.downcast_ref::<openless_core::BackendError>() {
            use openless_core::BackendErrorCode;
            return match error.code {
                BackendErrorCode::PermissionDenied => "backend_permission_denied",
                BackendErrorCode::InvalidArgument => "backend_invalid_argument",
                BackendErrorCode::Persistence => "backend_persistence",
                BackendErrorCode::OutcomeUnknown => "backend_outcome_unknown",
                BackendErrorCode::Busy => "backend_busy",
                BackendErrorCode::Unsupported => "backend_unsupported",
                _ => "backend_failed",
            };
        }
    }
    fallback
}

/// Produce a strictly redacted diagnostic message safe for logs, cached read errors,
/// and user-facing persistence errors. Never echoes raw JSON, secret bytes, or user paths.
pub(crate) fn redacted_vault_error_message(error: &anyhow::Error) -> &'static str {
    for cause in error.chain() {
        if cause.is::<CredentialPayloadDecodeError>()
            || cause.is::<serde_json::Error>()
            || cause.is::<std::str::Utf8Error>()
            || cause.is::<std::string::FromUtf8Error>()
        {
            return "credential payload could not be decoded";
        }
        if let Some(keyring_error) = cause.downcast_ref::<keyring::Error>() {
            return match keyring_error {
                keyring::Error::NoStorageAccess(_) => {
                    "system credential store access denied or locked"
                }
                keyring::Error::BadEncoding(_) => "credential payload could not be decoded",
                keyring::Error::TooLong(_, _) | keyring::Error::Invalid(_, _) => {
                    "system credential store rejected credential format"
                }
                _ => "system credential store unavailable",
            };
        }
        if let Some(failure) = cause.downcast_ref::<VaultCommitFailure>() {
            return match failure {
                VaultCommitFailure::Unchanged => "credential vault write failed before commit",
                VaultCommitFailure::Unknown => {
                    "credential vault commit result requires reconciliation"
                }
            };
        }
        if let Some(backend) = cause.downcast_ref::<openless_core::BackendError>() {
            use openless_core::BackendErrorCode;
            return match backend.code {
                BackendErrorCode::Busy => "credential store is busy",
                BackendErrorCode::OutcomeUnknown => {
                    "credential vault commit result requires reconciliation"
                }
                BackendErrorCode::PermissionDenied => {
                    "system credential store access denied or locked"
                }
                _ => "system credential store operation failed",
            };
        }
    }
    "system credential store operation failed"
}

pub(super) fn is_unchanged_commit_error(error: &anyhow::Error) -> bool {
    for cause in error.chain() {
        if let Some(VaultCommitFailure::Unchanged) = cause.downcast_ref::<VaultCommitFailure>() {
            return true;
        }
    }
    false
}
