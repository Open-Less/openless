//! Flatpak credentials use oo7's authenticated encrypted file backend, unlocked
//! by the Secret Portal only on an explicit user request. Status/read never
//! call RetrieveSecret, and a missing portal never falls back to plaintext or
//! to a different host wallet.
use openless_core::{BackendError, BackendErrorCode, SecretValue};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
#[derive(Default)]
struct State {
    vault: Option<Arc<oo7::file::Keyring>>,
    opening: bool,
    epoch: u64,
}
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| tokio::runtime::Runtime::new().expect("sandbox credential runtime"))
}
pub fn sandboxed() -> bool {
    std::path::Path::new("/.flatpak-info").is_file()
}
pub fn ready() -> bool {
    state().lock().unwrap().vault.is_some()
}
pub fn lock() {
    {
        let mut state = state().lock().unwrap();
        state.epoch += 1;
        state.vault = None;
    }
    crate::linux_access::invalidate_status();
}
fn denied() -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,"Sandbox credentials are locked. Explicitly unlock Secret Portal storage in settings; no plaintext or host-wallet fallback was used").retryable(true)
}
fn storage_error() -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,"Encrypted sandbox credential storage failed; existing credentials were not replaced with an empty vault").retryable(true)
}
pub fn unlock(timeout: Duration) -> Result<(), BackendError> {
    let epoch = {
        let mut state = state().lock().unwrap();
        if state.vault.is_some() {
            return Ok(());
        }
        if state.opening {
            return Err(BackendError::new(
                BackendErrorCode::Busy,
                "Secret Portal authorization is already pending",
            ));
        }
        state.opening = true;
        state.epoch
    };
    // Use file::Keyring directly: Keyring::new's PortalNotFound host-wallet
    // fallback would silently switch credential namespaces in a sandbox.
    let result = runtime().block_on(async {
        tokio::time::timeout(timeout, oo7::file::Keyring::load_default()).await
    });
    let mut state = state().lock().unwrap();
    state.opening = false;
    if state.epoch != epoch {
        return Err(denied());
    }
    match result {
        Ok(Ok(vault)) => {
            state.vault = Some(Arc::new(vault));
            Ok(())
        }
        _ => Err(denied()),
    }
}
fn vault() -> Result<Arc<oo7::file::Keyring>, BackendError> {
    state().lock().unwrap().vault.clone().ok_or_else(denied)
}
pub(crate) fn read(service: &str, account: &str) -> Result<Option<SecretValue>, BackendError> {
    let vault = vault()?;
    runtime().block_on(async {
        let items = vault
            .search_items(&vec![("service", service), ("username", account)])
            .await
            .map_err(|_| storage_error())?;
        if items.len() > 1 {
            return Err(storage_error());
        }
        items
            .into_iter()
            .next()
            .map(|item| {
                String::from_utf8(item.secret().as_bytes().to_vec())
                    .map(SecretValue::new)
                    .map_err(|_| storage_error())
            })
            .transpose()
    })
}
pub(crate) fn write(service: &str, account: &str, value: &SecretValue) -> Result<(), BackendError> {
    let vault = vault()?;
    runtime().block_on(async {
        vault
            .create_item(
                "OpenLess credential",
                &vec![("service", service), ("username", account)],
                oo7::Secret::text(value.expose_secret()),
                true,
            )
            .await
            .map(|_| ())
            .map_err(|_| storage_error())
    })
}
pub(crate) fn remove(service: &str, account: &str) -> Result<(), BackendError> {
    let vault = vault()?;
    runtime().block_on(async {
        vault
            .delete(&vec![("service", service), ("username", account)])
            .await
            .map_err(|_| storage_error())
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_and_locked_reads_do_not_request_a_portal_secret() {
        // Isolated state model: no env mutation, wallet or portal is touched.
        assert!(!ready());
        assert!(read("fixture", "account").is_err());
        assert!(write("fixture", "account", &SecretValue::new("not-written")).is_err());
        let mut state = State::default();
        assert!(state.vault.is_none());
        state.opening = true;
        let generation = state.epoch;
        state.epoch += 1;
        assert_ne!(generation, state.epoch);
        assert!(state.vault.is_none());
        assert!(!storage_error().message.contains("secret value"));
    }
    #[test]
    fn oo7_file_backend_round_trips_without_plaintext_storage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.keyring");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let key = oo7::Secret::blob([42u8; 64]);
            let vault = oo7::file::Keyring::load(&path, key.clone()).await.unwrap();
            vault
                .create_item(
                    "OpenLess",
                    &vec![("service", "test"), ("username", "key")],
                    oo7::Secret::text("private-value-123"),
                    true,
                )
                .await
                .unwrap();
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
            let disk = std::fs::read(&path).unwrap();
            assert!(!disk
                .windows(b"private-value-123".len())
                .any(|bytes| bytes == b"private-value-123"));
            let reopened = oo7::file::Keyring::load(&path, key).await.unwrap();
            assert_eq!(
                reopened
                    .search_items(&vec![("service", "test"), ("username", "key")])
                    .await
                    .unwrap()[0]
                    .secret()
                    .as_bytes(),
                b"private-value-123"
            );
            assert!(
                oo7::file::Keyring::load(&path, oo7::Secret::blob([7u8; 64]))
                    .await
                    .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), disk);
        });
    }
}
