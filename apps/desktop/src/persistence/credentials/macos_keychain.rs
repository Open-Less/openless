use std::sync::OnceLock;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use security_framework::os::macos::{
    keychain::{SecKeychain, SecPreferencesDomain},
    keychain_item::SecKeychainItem,
    passwords::find_generic_password,
};

use super::{CredentialsVault, VaultCommitFailure, KEYRING_SINGLE_CREDENTIALS_ACCOUNT};

#[derive(Default)]
enum PrimaryReference {
    #[default]
    Unloaded,
    Absent,
    Known(SecKeychainItem),
}

static PRIMARY_REFERENCE: OnceLock<Mutex<PrimaryReference>> = OnceLock::new();

fn reference() -> &'static Mutex<PrimaryReference> {
    PRIMARY_REFERENCE.get_or_init(|| Mutex::new(PrimaryReference::default()))
}

fn platform_error(error: security_framework::base::Error) -> anyhow::Error {
    let error = match error.code() {
        -25291 | -25292 | -25294 | -25293 | -25308 | -128 => {
            keyring::Error::NoStorageAccess(Box::new(error))
        }
        _ => keyring::Error::PlatformFailure(Box::new(error)),
    };
    anyhow::anyhow!(error)
}

/// Security.framework OSStatus codes that guarantee the Keychain rejected the
/// write without mutating the stored item.
fn is_unchanged_write_status(code: i32) -> bool {
    matches!(
        code,
        -128 // errSecUserCanceled
            | -25291 // errSecNotAvailable
            | -25292 // errSecReadOnly
            | -25293 // errSecAuthFailed
            | -25294 // errSecNoSuchKeychain
            | -25299 // errSecDuplicateItem
            | -25300 // errSecItemNotFound
            | -25308 // errSecInteractionNotAllowed
    )
}

fn user_keychain() -> Result<SecKeychain> {
    SecKeychain::default_for_domain(SecPreferencesDomain::User)
        .map_err(platform_error)
        .context("open macOS user keychain")
}

pub(super) fn read_primary() -> Result<Option<String>> {
    let keychain = user_keychain()?;
    match find_generic_password(
        Some(&[keychain]),
        CredentialsVault::SERVICE_NAME,
        KEYRING_SINGLE_CREDENTIALS_ACCOUNT,
    ) {
        Ok((bytes, item)) => {
            let bytes = zeroize::Zeroizing::new(bytes.to_owned());
            let raw = std::str::from_utf8(&bytes)
                .map_err(|_| anyhow::anyhow!("invalid macOS credential encoding"))?
                .to_owned();
            *reference().lock() = PrimaryReference::Known(item);
            Ok(Some(raw))
        }
        Err(error) if error.code() == -25300 => {
            *reference().lock() = PrimaryReference::Absent;
            Ok(None)
        }
        Err(error) => {
            *reference().lock() = PrimaryReference::Unloaded;
            Err(platform_error(error)).context("read macOS credential vault")
        }
    }
}

pub(super) fn write_primary(raw: &str) -> Result<()> {
    let unloaded = matches!(*reference().lock(), PrimaryReference::Unloaded);
    if unloaded && read_primary().is_err() {
        return Err(VaultCommitFailure::Unchanged.into());
    }
    let mut item = match &*reference().lock() {
        PrimaryReference::Known(item) => Some(item.clone()),
        PrimaryReference::Absent => None,
        PrimaryReference::Unloaded => return Err(VaultCommitFailure::Unchanged.into()),
    };
    let result = if let Some(item) = item.as_mut() {
        item.set_password(raw.as_bytes())
    } else {
        let keychain = match user_keychain() {
            Ok(keychain) => keychain,
            Err(_) => {
                *reference().lock() = PrimaryReference::Unloaded;
                return Err(VaultCommitFailure::Unchanged.into());
            }
        };
        keychain.add_generic_password(
            CredentialsVault::SERVICE_NAME,
            KEYRING_SINGLE_CREDENTIALS_ACCOUNT,
            raw.as_bytes(),
        )
    };
    match result {
        Ok(()) => {
            if item.is_none() {
                *reference().lock() = PrimaryReference::Unloaded;
            }
            Ok(())
        }
        Err(error) => {
            *reference().lock() = PrimaryReference::Unloaded;
            let status = error.code();
            if is_unchanged_write_status(status) {
                log::warn!("[vault] macOS primary write rejected status={status} outcome=unchanged");
                Err(VaultCommitFailure::Unchanged.into())
            } else {
                log::warn!("[vault] macOS primary write failed status={status} outcome=unknown");
                Err(VaultCommitFailure::Unknown.into())
            }
        }
    }
}
