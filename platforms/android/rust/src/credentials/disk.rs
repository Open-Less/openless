use base64::Engine;
use openless_core::{BackendError, BackendErrorCode};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use zeroize::Zeroizing;

pub(super) const AAD: &[u8] =
    b"openless-android-credentials\x002\x00com.openless.app\x00credentials.v1";
const MAX_CREDENTIAL_BYTES: u64 = 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialRoots {
    pub primary: PathBuf,
    pub legacy_dirs: Vec<PathBuf>,
}

impl CredentialRoots {
    pub fn primary_only(primary: PathBuf) -> Self {
        Self {
            primary,
            legacy_dirs: Vec::new(),
        }
    }

    /// Build primary and trusted app-private legacy roots strictly confined within
    /// `app_private_root`. Never scans public `/tmp` or `/data/local/tmp` or escapes
    /// the app sandbox via symlinks or `..`.
    pub fn from_app_private_dirs(
        app_private_root: &Path,
        files_dir: &Path,
        cache_dir: Option<&Path>,
        env_tauri_dir: Option<&Path>,
        env_tmpdir: Option<&Path>,
    ) -> Self {
        let primary = files_dir.join("OpenLess");
        let Some(boundary) = canonical_private_boundary(app_private_root) else {
            return Self::primary_only(primary);
        };
        let canonical_primary = resolve_within_boundary(&boundary, &primary);
        let mut legacy_dirs = Vec::new();
        let mut push_parent = |parent: &Path| {
            let candidate = parent.join("OpenLess");
            let Some(resolved) = resolve_within_boundary(&boundary, &candidate) else {
                return;
            };
            if canonical_primary.as_ref() == Some(&resolved) || resolved == primary {
                return;
            }
            if !legacy_dirs.contains(&resolved) {
                legacy_dirs.push(resolved);
            }
        };
        if let Some(dir) = env_tauri_dir.filter(|p| !p.as_os_str().is_empty()) {
            push_parent(dir);
        }
        push_parent(app_private_root);
        if let Some(dir) = cache_dir.filter(|p| !p.as_os_str().is_empty()) {
            push_parent(dir);
        }
        if let Some(dir) = env_tmpdir.filter(|p| !p.as_os_str().is_empty()) {
            push_parent(dir);
        }
        Self {
            primary,
            legacy_dirs,
        }
    }
}

#[cfg(unix)]
fn is_owned_private_dir(meta: &fs::Metadata) -> bool {
    let euid = unsafe { libc::geteuid() };
    meta.is_dir() && meta.uid() == euid && (meta.mode() & 0o002) == 0
}

#[cfg(not(unix))]
fn is_owned_private_dir(meta: &fs::Metadata) -> bool {
    meta.is_dir()
}

fn canonical_private_boundary(app_private_root: &Path) -> Option<PathBuf> {
    if !app_private_root.is_absolute() {
        return None;
    }
    let resolved = fs::canonicalize(app_private_root).ok()?;
    let meta = fs::metadata(&resolved).ok()?;
    if !is_owned_private_dir(&meta) {
        return None;
    }
    Some(resolved)
}

fn resolve_within_boundary(boundary: &Path, candidate: &Path) -> Option<PathBuf> {
    if !candidate.is_absolute()
        || candidate
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return None;
    }
    let mut existing = candidate.to_path_buf();
    let mut suffix = Vec::new();
    loop {
        match fs::symlink_metadata(&existing) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let canon = fs::canonicalize(&existing).ok()?;
                    if !canon.starts_with(boundary) {
                        return None;
                    }
                    // Reject any symlink whose parent is already inside the private boundary.
                    if existing
                        .parent()
                        .and_then(|parent| fs::canonicalize(parent).ok())
                        .is_some_and(|parent| parent.starts_with(boundary))
                    {
                        return None;
                    }
                }
                let mut resolved = fs::canonicalize(&existing).ok()?;
                for part in suffix.into_iter().rev() {
                    resolved.push(part);
                }
                if !resolved.starts_with(boundary) {
                    return None;
                }
                let mut current = boundary.to_path_buf();
                if let Ok(rel) = resolved.strip_prefix(boundary) {
                    for comp in rel.components() {
                        current.push(comp);
                        match fs::symlink_metadata(&current) {
                            Ok(step_meta) => {
                                if step_meta.file_type().is_symlink()
                                    || !is_owned_private_dir(&step_meta)
                                {
                                    return None;
                                }
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                            Err(_) => return None,
                        }
                    }
                }
                return Some(resolved);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let name = existing.file_name()?.to_os_string();
                suffix.push(name);
                if !existing.pop() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CryptoError {
    KeyMissingOrInvalidated,
    AuthenticationFailed,
    TemporarilyUnavailable,
    Malformed,
}

impl CryptoError {
    pub(super) fn into_backend_error(self) -> BackendError {
        let message = match self {
            Self::KeyMissingOrInvalidated => {
                "Android credential keystore key is missing or invalidated; existing vault preserved"
            }
            Self::AuthenticationFailed => {
                "Android credential authentication failed; existing vault preserved"
            }
            Self::TemporarilyUnavailable => {
                "Android credential keystore is temporarily unavailable; existing vault preserved"
            }
            Self::Malformed => {
                "Android credential packet is malformed; existing vault preserved"
            }
        };
        BackendError::new(BackendErrorCode::Persistence, message)
    }
}

pub(super) fn error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "Android v2 credential persistence failed; existing data and keys are preserved",
    )
}
pub(super) fn conflict() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "conflicting Android credential vaults detected; existing files preserved",
    )
}
pub(super) fn downgrade_rejected() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "legacy unencrypted credentials are rejected after v2 migration; existing vault preserved",
    )
}
pub(super) fn unsupported() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "unsupported credential vault feature or format; existing vault preserved",
    )
}

pub(super) trait Crypto: Send + Sync {
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError>;
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError>;
    fn migration_complete(&self) -> Result<bool, CryptoError>;
    fn mark_migration_complete(&self) -> Result<(), CryptoError>;
}

pub(super) struct JavaCrypto;
fn response(
    method: &str,
    bytes: Option<(&[u8], &[u8])>,
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let response = Zeroizing::new(
        crate::context::vault(method, bytes).map_err(|_| CryptoError::TemporarilyUnavailable)?,
    );
    let Some((&status, payload)) = response.split_first() else {
        return Err(CryptoError::TemporarilyUnavailable);
    };
    match status {
        0 => Ok(Zeroizing::new(payload.to_vec())),
        1 => Err(CryptoError::KeyMissingOrInvalidated),
        2 => Err(CryptoError::AuthenticationFailed),
        3 => Err(CryptoError::TemporarilyUnavailable),
        4 => Err(CryptoError::Malformed),
        _ => Err(CryptoError::TemporarilyUnavailable),
    }
}
impl Crypto for JavaCrypto {
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        response("open", Some((packet, aad)))
    }
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        response("seal", Some((plaintext, aad)))
    }
    fn migration_complete(&self) -> Result<bool, CryptoError> {
        let payload = response("migrationComplete", None)?;
        match payload.as_slice() {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(CryptoError::Malformed),
        }
    }
    fn mark_migration_complete(&self) -> Result<(), CryptoError> {
        response("markMigrationComplete", None).map(|_| ())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    version: u32,
    account: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    BeforeTemp,
    AfterTempSync,
    AfterPendingSync,
    AfterMarker,
    AfterRename,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileIdentity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
}

pub(super) struct CleanupTarget {
    path: PathBuf,
    identity: FileIdentity,
    bytes: Zeroizing<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MigrationAction {
    None,
    PromotePending,
    CleanupOnly,
    RewriteV2,
}

pub(super) struct ResolvedVault {
    pub root: super::Root,
    pub action: MigrationAction,
    pub cleanup: Vec<CleanupTarget>,
}

pub(super) struct FileLock {
    #[cfg(unix)]
    _file: File,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Pending,
    Main,
    Legacy,
    Temp,
}

struct Image {
    slot: Slot,
    root: super::Root,
    encrypted: bool,
}

pub(super) struct Disk {
    pub path: PathBuf,
    pub legacy_dirs: Vec<PathBuf>,
    pub crypto: Arc<dyn Crypto>,
    #[cfg(test)]
    pub fault: std::sync::Mutex<Option<Stage>>,
}

fn dir_paths(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let main = dir.join("credentials.enc.json");
    let pending = main.with_extension("json.pending");
    let legacy = main.with_extension("legacy.tmp");
    let tmp = main.with_extension("json.tmp");
    (main, pending, legacy, tmp)
}

impl Disk {
    pub fn new(roots: CredentialRoots, crypto: Arc<dyn Crypto>) -> Self {
        Self {
            path: roots.primary.join("credentials.enc.json"),
            legacy_dirs: roots.legacy_dirs,
            crypto,
            #[cfg(test)]
            fault: std::sync::Mutex::new(None),
        }
    }

    fn fault(&self, stage: Stage) -> Result<(), BackendError> {
        #[cfg(not(test))]
        let _ = stage;
        #[cfg(test)]
        {
            let mut fault = self.fault.lock().map_err(|_| error())?;
            if *fault == Some(stage) {
                *fault = None;
                return Err(error());
            }
        }
        Ok(())
    }

    pub fn pending(&self) -> PathBuf {
        self.path.with_extension("json.pending")
    }
    pub fn legacy(&self) -> PathBuf {
        self.path.with_extension("legacy.tmp")
    }
    pub fn temporary(&self) -> PathBuf {
        self.path.with_extension("json.tmp")
    }
    pub fn lock_path(&self) -> PathBuf {
        self.path.with_extension("lock")
    }

    fn primary_dir(&self) -> Result<&Path, BackendError> {
        self.path.parent().ok_or_else(error)
    }

    /// Cross-process shared lock (`flock(LOCK_SH)`). Does not create directories when absent.
    pub fn lock_shared(&self) -> Result<Option<FileLock>, BackendError> {
        let parent = self.primary_dir()?;
        if !parent.exists() {
            return Ok(None);
        }
        acquire_file_lock(&self.lock_path(), false).map(Some)
    }

    /// Cross-process exclusive lock (`flock(LOCK_EX)`), serializing main app / IME processes.
    pub fn lock_exclusive(&self) -> Result<FileLock, BackendError> {
        let parent = self.primary_dir()?;
        ensure_private_dir(parent)?;
        acquire_file_lock(&self.lock_path(), true)
    }

    pub fn decrypt(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        let envelope: Envelope = match serde_json::from_slice(bytes) {
            Ok(envelope) => envelope,
            Err(_) => {
                if let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) {
                    if value.is_object()
                        && (value.get("format").and_then(serde_json::Value::as_str)
                            != Some("openless-android-credentials")
                            || value.get("version").and_then(serde_json::Value::as_u64) != Some(2))
                    {
                        return Err(unsupported());
                    }
                }
                return Err(error());
            }
        };
        if envelope.format != "openless-android-credentials"
            || envelope.version != 2
            || envelope.account != "credentials.v1"
        {
            return Err(unsupported());
        }
        let nonce = base64::engine::general_purpose::STANDARD
            .decode(envelope.nonce)
            .map_err(|_| error())?;
        let ciphertext = base64::engine::general_purpose::STANDARD
            .decode(envelope.ciphertext)
            .map_err(|_| error())?;
        if nonce.len() != 12 || ciphertext.len() < 16 {
            return Err(error());
        }
        let mut packet = Zeroizing::new(vec![12]);
        packet.extend(nonce);
        packet.extend(ciphertext);
        self.crypto
            .open(&packet, AAD)
            .map_err(CryptoError::into_backend_error)
    }

    fn decode_legacy_base64(
        &self,
        bytes: &[u8],
        enforce_anti_downgrade: bool,
    ) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        if enforce_anti_downgrade
            && self
                .crypto
                .migration_complete()
                .map_err(CryptoError::into_backend_error)?
        {
            return Err(downgrade_rejected());
        }
        let plaintext = Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(bytes)
                .map_err(|_| error())?,
        );
        if plaintext.is_empty() {
            return Err(error());
        }
        Ok(plaintext)
    }

    /// Lightweight, side-effect-free check for whether local migration, pending promotion,
    /// legacy-dir import, or leftover cleanup is waiting.
    pub fn has_local_migration_work(&self) -> Result<bool, BackendError> {
        if inspect_owned_regular(&self.pending())?.is_some()
            || inspect_owned_regular(&self.legacy())?.is_some()
            || inspect_owned_regular(&self.temporary())?.is_some()
        {
            return Ok(true);
        }
        if let Some((bytes, _)) = read_owned_regular(&self.path)? {
            let first = bytes
                .iter()
                .copied()
                .find(|byte| !byte.is_ascii_whitespace());
            if !matches!(first, Some(b'{')) {
                return Ok(true);
            }
        }
        for dir in &self.legacy_dirs {
            let (main, pending, legacy, tmp) = dir_paths(dir);
            for path in [&pending, &main, &legacy, &tmp] {
                if inspect_owned_regular(path)?.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn parse_image(
        &self,
        slot: Slot,
        bytes: &[u8],
        enforce_marker: bool,
    ) -> Result<Image, BackendError> {
        let encrypted = bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{');
        if (slot == Slot::Pending && !encrypted) || (slot == Slot::Legacy && encrypted) {
            return Err(error());
        }
        let plaintext = if encrypted {
            self.decrypt(bytes)?
        } else {
            self.decode_legacy_base64(bytes, enforce_marker)?
        };
        let mut root = super::Root(serde_json::from_slice(&plaintext).map_err(|_| error())?);
        super::recover_custom_omni(&mut root.0)?;
        if encrypted {
            super::validate_root(&root.0)?;
        } else {
            super::validate_legacy_root(&mut root.0)?;
        }
        Ok(Image {
            slot,
            root,
            encrypted,
        })
    }

    /// Inspect before mutating. Pending is a verified write intent. The old main
    /// may differ from that intent. A legacy scrub backup is obsolete after a
    /// verified v2 commit. A .json.tmp may be the only copy of a different
    /// vault, so never treat a decryption failure as evidence of a partial write.
    fn inspect_dir(
        &self,
        dir: &Path,
        primary: bool,
        authenticated_primary: bool,
        cleanup: &mut Vec<CleanupTarget>,
    ) -> Result<Option<Image>, BackendError> {
        let (main, pending, legacy, tmp) = dir_paths(dir);
        let mut chosen: Option<Image> = None;
        let mut empty = false;
        let first_target = cleanup.len();
        for (slot, path) in [
            (Slot::Pending, pending),
            (Slot::Main, main),
            (Slot::Legacy, legacy),
            (Slot::Temp, tmp),
        ] {
            let Some((bytes, identity)) = read_owned_regular(&path)? else {
                continue;
            };
            let authenticated =
                authenticated_primary || chosen.as_ref().is_some_and(|v| v.encrypted);
            // The previous writer created .json.tmp before writing. An empty
            // or truncated temp next to a verified image is not authoritative.
            // Retain the bytes. Never catch decryption or schema errors here.
            if slot == Slot::Temp && chosen.is_some() && incomplete_temp(&bytes) {
                continue;
            }
            if bytes.is_empty() {
                // Empty main can precede a valid sidecar. Old interrupted cleanup
                // may have left an empty backup next to an authenticated primary.
                if !authenticated && slot != Slot::Main {
                    return Err(error());
                }
                empty = true;
            } else {
                let image = self.parse_image(slot, &bytes, !authenticated)?;
                if let Some(preferred) = &chosen {
                    let superseded = (preferred.slot == Slot::Pending && slot == Slot::Main)
                        || (preferred.encrypted && slot == Slot::Legacy);
                    if !superseded && preferred.root.0 != image.root.0 {
                        return Err(conflict());
                    }
                } else {
                    chosen = Some(image);
                }
            }
            if !primary || matches!(slot, Slot::Legacy | Slot::Temp) {
                cleanup.push(CleanupTarget {
                    path,
                    identity,
                    bytes,
                });
            }
        }
        if empty && chosen.is_none() && !authenticated_primary {
            return Err(error());
        }
        // A crash during cleanup must never reveal an older main by removing
        // its authoritative pending image first.
        cleanup[first_target..].reverse();
        Ok(chosen)
    }

    pub fn resolve(&self) -> Result<Option<ResolvedVault>, BackendError> {
        let mut cleanup = Vec::new();
        let mut source = self.inspect_dir(self.primary_dir()?, true, false, &mut cleanup)?;
        let primary = source.is_some();
        let authenticated = source.as_ref().is_some_and(|image| image.encrypted);
        for dir in &self.legacy_dirs {
            let Some(other) = self.inspect_dir(dir, false, authenticated, &mut cleanup)? else {
                continue;
            };
            if let Some(current) = &source {
                if current.root.0 != other.root.0 {
                    return Err(conflict());
                }
            } else {
                source = Some(other);
            }
        }
        let Some(image) = source else { return Ok(None) };
        let action = match (primary, image.encrypted, image.slot) {
            (true, true, Slot::Pending) => MigrationAction::PromotePending,
            (true, true, Slot::Main) if cleanup.is_empty() => MigrationAction::None,
            (true, true, Slot::Main) => MigrationAction::CleanupOnly,
            _ => MigrationAction::RewriteV2,
        };
        Ok(Some(ResolvedVault {
            root: image.root,
            action,
            cleanup,
        }))
    }

    pub fn recover_pending(
        &self,
        cleanup: &[CleanupTarget],
        changed: &mut bool,
    ) -> Result<(), BackendError> {
        let pending = self.pending();
        let Some((bytes, _)) = read_owned_regular(&pending)? else {
            return Ok(());
        };
        let _ = inspect_owned_regular(&self.path)?;
        let _ = self.decrypt(&bytes)?;
        *changed = true;
        self.crypto
            .mark_migration_complete()
            .map_err(CryptoError::into_backend_error)?;
        private_file(&pending)?;
        fs::rename(&pending, &self.path).map_err(|_| error())?;
        private_file(&self.path)?;
        sync_parent(&self.path)?;
        self.cleanup_verified(cleanup)
    }

    pub fn finalize_v2_and_cleanup(&self, cleanup: &[CleanupTarget]) -> Result<(), BackendError> {
        private_file(&self.path)?;
        sync_parent(&self.path)?;
        self.crypto
            .mark_migration_complete()
            .map_err(CryptoError::into_backend_error)?;
        self.cleanup_verified(cleanup)
    }

    pub fn persist(
        &self,
        plaintext: &[u8],
        cleanup: &[CleanupTarget],
        changed: &mut bool,
    ) -> Result<(), BackendError> {
        let _ = inspect_owned_regular(&self.path)?;
        let packet = self
            .crypto
            .seal(plaintext, AAD)
            .map_err(CryptoError::into_backend_error)?;
        if packet.first() != Some(&12) || packet.len() < 29 {
            return Err(error());
        }
        let reopened = self
            .crypto
            .open(&packet, AAD)
            .map_err(CryptoError::into_backend_error)?;
        if reopened.as_slice() != plaintext {
            return Err(error());
        }
        let bytes = serde_json::to_vec(&Envelope {
            format: "openless-android-credentials".into(),
            version: 2,
            account: "credentials.v1".into(),
            nonce: base64::engine::general_purpose::STANDARD.encode(&packet[1..13]),
            ciphertext: base64::engine::general_purpose::STANDARD.encode(&packet[13..]),
        })
        .map_err(|_| error())?;
        let parent = self.primary_dir()?;
        ensure_private_dir(parent)?;
        if inspect_owned_regular(&self.pending())?.is_some() {
            return Err(error());
        }
        // Use a unique staging path so we never clobber a sole-copy legacy `.json.tmp`
        // before commit or collide with stale temp artifacts.
        let staging = unique_sibling_path(&self.path, "staging");
        self.fault(Stage::BeforeTemp)?;
        let result = (|| {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options
                .mode(0o600)
                .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW);
            let mut file = options.open(&staging).map_err(|_| error())?;
            file.write_all(&bytes).map_err(|_| error())?;
            file.flush().map_err(|_| error())?;
            file.sync_all().map_err(|_| error())?;
            drop(file);
            private_file(&staging)?;
            self.fault(Stage::AfterTempSync)?;
            let Some((reread, _)) = read_owned_regular(&staging)? else {
                return Err(error());
            };
            if self.decrypt(&reread)?.as_slice() != plaintext {
                return Err(error());
            }
            fs::rename(&staging, self.pending()).map_err(|_| error())?;
            *changed = true;
            sync_parent(&self.path)?;
            self.fault(Stage::AfterPendingSync)?;
            self.crypto
                .mark_migration_complete()
                .map_err(CryptoError::into_backend_error)?;
            self.fault(Stage::AfterMarker)?;
            fs::rename(self.pending(), &self.path).map_err(|_| error())?;
            self.fault(Stage::AfterRename)?;
            private_file(&self.path)?;
            sync_parent(&self.path)?;
            self.cleanup_verified(cleanup)
        })();
        if result.is_err() && !*changed {
            let _ = fs::remove_file(&staging);
        }
        result
    }

    fn cleanup_verified(&self, targets: &[CleanupTarget]) -> Result<(), BackendError> {
        for target in targets {
            remove_verified_file(&target.path, target.identity, &target.bytes)?;
        }
        Ok(())
    }
}

fn incomplete_temp(bytes: &[u8]) -> bool {
    match bytes.iter().find(|b| !b.is_ascii_whitespace()) {
        None => true,
        Some(b'{' | b'[') => {
            serde_json::from_slice::<serde::de::IgnoredAny>(bytes).is_err_and(|err| err.is_eof())
        }
        // Legacy copies were standard base64. Preserve unrelated bytes.
        _ => !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')),
    }
}

fn unique_sibling_path(path: &Path, tag: &str) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "credentials.enc.json".into());
    path.with_file_name(format!("{name}.{tag}-{}-{seq}", std::process::id()))
}

fn metadata_identity(meta: &fs::Metadata) -> Result<FileIdentity, BackendError> {
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(error());
    }
    #[cfg(unix)]
    {
        let euid = unsafe { libc::geteuid() };
        if meta.uid() != euid || meta.nlink() != 1 {
            return Err(error());
        }
        Ok(FileIdentity {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
        })
    }
    #[cfg(not(unix))]
    {
        Ok(FileIdentity { len: meta.len() })
    }
}

pub(super) fn inspect_owned_regular(path: &Path) -> Result<Option<FileIdentity>, BackendError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => metadata_identity(&meta).map(Some),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(error()),
    }
}

type OwnedBytes = (Zeroizing<Vec<u8>>, FileIdentity);

fn read_owned_regular(path: &Path) -> Result<Option<OwnedBytes>, BackendError> {
    let Some(lstat_id) = inspect_owned_regular(path)? else {
        return Ok(None);
    };
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error()),
    };
    let fstat = file.metadata().map_err(|_| error())?;
    let fstat_id = metadata_identity(&fstat)?;
    if fstat_id != lstat_id || fstat_id.len > MAX_CREDENTIAL_BYTES {
        return Err(error());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(fstat_id.len as usize));
    let read_len = file
        .take(MAX_CREDENTIAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error())?;
    if read_len as u64 != fstat_id.len {
        return Err(error());
    }
    Ok(Some((bytes, fstat_id)))
}

/// Only a successfully decoded image (or an empty cleanup marker) is
/// scheduled for removal. Check the exact bytes as well as the identity:
/// a writer may have modified the original inode without changing its length.
/// Unlink directly. Truncation could damage a second link, and replacing with
/// empty content could strand an unreadable file after a crash.
pub(super) fn remove_verified_file(
    path: &Path,
    expected: FileIdentity,
    verified_bytes: &[u8],
) -> Result<(), BackendError> {
    let Some((bytes, current_id)) = read_owned_regular(path)? else {
        return Ok(());
    };
    if current_id != expected || bytes.as_slice() != verified_bytes {
        return Err(error());
    }
    match fs::remove_file(path) {
        Ok(()) => sync_parent(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(error()),
    }
}

fn ensure_private_dir(path: &Path) -> Result<(), BackendError> {
    fs::create_dir_all(path).map_err(|_| error())?;
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|_| error())?;
    Ok(())
}

fn private_file(path: &Path) -> Result<(), BackendError> {
    if inspect_owned_regular(path)?.is_none() {
        return Err(error());
    }
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|_| error())?;
    Ok(())
}

#[cfg(unix)]
fn acquire_file_lock(path: &Path, exclusive: bool) -> Result<FileLock, BackendError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    options
        .mode(0o600)
        .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW);
    let file = options.open(path).map_err(|_| error())?;
    let meta = file.metadata().map_err(|_| error())?;
    let _ = metadata_identity(&meta)?;
    let op = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    loop {
        let rc = unsafe { libc::flock(file.as_raw_fd(), op) };
        if rc == 0 {
            return Ok(FileLock { _file: file });
        }
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(error());
    }
}

#[cfg(not(unix))]
fn acquire_file_lock(_path: &Path, _exclusive: bool) -> Result<FileLock, BackendError> {
    Ok(FileLock {})
}

#[cfg(not(windows))]
fn sync_parent(path: &Path) -> Result<(), BackendError> {
    File::open(path.parent().ok_or_else(error)?)
        .and_then(|d| d.sync_all())
        .map_err(|_| error())
}
#[cfg(windows)]
fn sync_parent(_path: &Path) -> Result<(), BackendError> {
    Ok(())
}

// Separate packets keep device keys out of ordinary provider and IME reads.
impl Disk {
    fn protected_path(&self, account: &str) -> Result<PathBuf, BackendError> {
        if account != openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT {
            openless_core::credentials::SyncSecretAccount::new(account)?;
        }
        Ok(self.primary_dir()?.join(format!("protected-{account}.enc")))
    }
    pub(super) fn protected_read(
        &self,
        account: &str,
    ) -> Result<Option<openless_core::SecretValue>, BackendError> {
        let _lock = self.lock_shared()?;
        let Some((packet, _)) = read_owned_regular(&self.protected_path(account)?)? else {
            return Ok(None);
        };
        let bytes = self
            .crypto
            .open(&packet, account.as_bytes())
            .map_err(CryptoError::into_backend_error)?;
        Ok(Some(openless_core::SecretValue::new(
            std::str::from_utf8(&bytes).map_err(|_| error())?,
        )))
    }
    pub(super) fn protected_update(
        &self,
        account: &str,
        value: Option<&str>,
    ) -> Result<(), BackendError> {
        let _lock = self.lock_exclusive()?;
        let path = self.protected_path(account)?;
        let exists = inspect_owned_regular(&path)?.is_some();
        let Some(value) = value else {
            if exists {
                fs::remove_file(&path).map_err(|_| error())?;
                sync_parent(&path)?;
            }
            return Ok(());
        };
        let aad = account.as_bytes();
        let bytes = self
            .crypto
            .seal(value.as_bytes(), aad)
            .map_err(CryptoError::into_backend_error)?;
        let staging = unique_sibling_path(&path, "staging");
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        options
            .mode(0o600)
            .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW);
        let mut file = options.open(&staging).map_err(|_| error())?;
        let result = (|| {
            file.write_all(&bytes).map_err(|_| error())?;
            file.sync_all().map_err(|_| error())?;
            drop(file);
            let (stored, _) = read_owned_regular(&staging)?.ok_or_else(error)?;
            let reopened = self
                .crypto
                .open(&stored, aad)
                .map_err(CryptoError::into_backend_error)?;
            if reopened.as_slice() != value.as_bytes() {
                return Err(error());
            }
            fs::rename(&staging, &path).map_err(|_| error())?;
            sync_parent(&path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        result
    }
}
