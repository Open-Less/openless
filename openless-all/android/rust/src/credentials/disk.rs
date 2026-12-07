//! Existing Android v2 envelope protocol, with no key reset or legacy fallback.
//! Journal/restore recovery is owned by Core; this module only promotes a verified
//! v2 .json.pending candidate under an ordinary mutation or Core restore permit.
//! Local-only OAuth/sync-key envelopes use the same verified persistence protocol
//! under the vault operation lock, without altering the provider generation.
use base64::Engine;
use openless_core::{BackendError, BackendErrorCode};
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

pub(super) const AAD: &[u8] =
    b"openless-android-credentials\x002\x00com.openless.app\x00credentials.v1";
pub(super) fn error() -> BackendError {
    BackendError::new(
        BackendErrorCode::Persistence,
        "Android v2 credential persistence failed; existing data and keys are preserved",
    )
}
pub(super) fn unsupported() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "legacy credential migration or secure restore is not ported; existing vault preserved",
    )
}
pub(super) trait Crypto: Send + Sync {
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError>;
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError>;
    fn mark_migration_complete(&self) -> Result<(), BackendError>;
}
pub(super) struct JavaCrypto;
fn response(
    method: &str,
    bytes: Option<(&[u8], &[u8])>,
) -> Result<Zeroizing<Vec<u8>>, BackendError> {
    let response = Zeroizing::new(crate::context::vault(method, bytes).map_err(|_| error())?);
    if response.first() != Some(&0) {
        return Err(error());
    }
    Ok(Zeroizing::new(response[1..].to_vec()))
}
impl Crypto for JavaCrypto {
    fn open(&self, packet: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        response("open", Some((packet, aad)))
    }
    fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        response("seal", Some((plaintext, aad)))
    }
    fn mark_migration_complete(&self) -> Result<(), BackendError> {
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
pub(super) struct Disk {
    pub path: PathBuf,
    pub crypto: Arc<dyn Crypto>,
    #[cfg(test)]
    pub fault: std::sync::Mutex<Option<Stage>>,
}
impl Disk {
    pub fn new(path: PathBuf, crypto: Arc<dyn Crypto>) -> Self {
        Self {
            path,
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
    fn legacy(&self) -> PathBuf {
        self.path.with_extension("legacy.tmp")
    }
    fn temporary(&self) -> PathBuf {
        self.path.with_extension("json.tmp")
    }
    pub fn decrypt(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, BackendError> {
        let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| unsupported())?;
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
        self.crypto.open(&packet, AAD)
    }
    pub fn validate_main_root(
        &self,
        validate: impl FnOnce(&serde_json::Value) -> Result<(), BackendError>,
    ) -> Result<(), BackendError> {
        if !present_regular(&self.path)? {
            return Ok(());
        }
        let bytes = fs::read(&self.path).map_err(|_| error())?;
        let plaintext = self.decrypt(&bytes)?;
        let root = super::Root(serde_json::from_slice(&plaintext).map_err(|_| error())?);
        validate(&root.0)
    }
    pub fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, BackendError> {
        if present_regular(&self.legacy())? {
            return Err(unsupported());
        }
        for path in [self.pending(), self.path.clone()] {
            if !present_regular(&path)? {
                continue;
            }
            let bytes = fs::read(path).map_err(|_| error())?;
            if bytes.is_empty() {
                return Err(error());
            }
            return self.decrypt(&bytes).map(Some);
        }
        Ok(None)
    }
    /// Provider calls hold the storage mutex and a Core ordinary/exclusive permit.
    /// Local-only bindings hold the same mutex and their own account-bound crypto.
    /// `changed` is set before uncertain durable effects, preventing abort-unmodified.
    pub fn recover(&self, changed: &mut bool) -> Result<(), BackendError> {
        if present_regular(&self.legacy())? {
            return Err(unsupported());
        }
        let pending = self.pending();
        if !present_regular(&pending)? {
            return Ok(());
        }
        let bytes = fs::read(&pending).map_err(|_| error())?;
        // Validation of the decrypted root happens in Storage before this promotion.
        let _ = self.decrypt(&bytes)?;
        *changed = true;
        self.crypto.mark_migration_complete()?;
        private_file(&pending)?;
        fs::rename(&pending, &self.path).map_err(|_| error())?;
        private_file(&self.path)?;
        sync_parent(&self.path)
    }
    pub fn persist(&self, plaintext: &[u8], changed: &mut bool) -> Result<(), BackendError> {
        let packet = self.crypto.seal(plaintext, AAD)?;
        if packet.first() != Some(&12) || packet.len() < 29 {
            return Err(error());
        }
        let reopened = self.crypto.open(&packet, AAD)?;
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
        let parent = self.path.parent().ok_or_else(error)?;
        fs::create_dir_all(parent).map_err(|_| error())?;
        #[cfg(unix)]
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).map_err(|_| error())?;
        if present_regular(&self.pending())? {
            return Err(error());
        }
        // Unverified .json.tmp is never an authority. Replace only this exact
        // regular sibling file, never follow a symlink or erase the main vault.
        let temporary = self.temporary();
        if present_regular(&temporary)? {
            fs::remove_file(&temporary).map_err(|_| error())?;
        }
        self.fault(Stage::BeforeTemp)?;
        let result = (|| {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options
                .mode(0o600)
                .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW);
            let mut file = options.open(&temporary).map_err(|_| error())?;
            file.write_all(&bytes).map_err(|_| error())?;
            file.flush().map_err(|_| error())?;
            file.sync_all().map_err(|_| error())?;
            drop(file);
            self.fault(Stage::AfterTempSync)?;
            let reread = fs::read(&temporary).map_err(|_| error())?;
            if self.decrypt(&reread)?.as_slice() != plaintext {
                return Err(error());
            }
            fs::rename(&temporary, self.pending()).map_err(|_| error())?;
            *changed = true;
            sync_parent(&self.path)?;
            self.fault(Stage::AfterPendingSync)?;
            self.crypto.mark_migration_complete()?;
            self.fault(Stage::AfterMarker)?;
            fs::rename(self.pending(), &self.path).map_err(|_| error())?;
            self.fault(Stage::AfterRename)?;
            private_file(&self.path)?;
            sync_parent(&self.path)
        })();
        if result.is_err() && !*changed {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}
fn present_regular(path: &Path) -> Result<bool, BackendError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => Ok(true),
        Ok(_) => Err(error()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(error()),
    }
}
fn private_file(path: &Path) -> Result<(), BackendError> {
    if !present_regular(path)? {
        return Err(error());
    }
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|_| error())?;
    Ok(())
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
