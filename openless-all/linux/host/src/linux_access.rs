use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const VAULT_UNLOCK_TIMEOUT: Duration = Duration::from_secs(120);

pub const VAULT_LOCKED_MESSAGE: &str =
    "The keyring is locked: unlock it in the system dialog and retry. Saved keys were not deleted.";

pub const VAULT_UNLOCK_CANCELLED_MESSAGE: &str =
    "The keyring is still locked (cancelled or timed out). Unlock it and retry; saved keys were not lost.";

pub fn vault_locked_error() -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::VaultLocked,
        VAULT_LOCKED_MESSAGE,
    )
    .retryable(true)
}

fn vault_unlock_cancelled_error() -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::Persistence,
        VAULT_UNLOCK_CANCELLED_MESSAGE,
    )
    .retryable(true)
}

fn vault_probe_error(message: &str) -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::Persistence,
        message.to_string(),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckState {
    #[default]
    Unknown,
    Ready,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyringState {
    #[default]
    Unknown,
    Ready,
    Locked,
    MissingService,
    MissingCollection,
    TemporaryVault,
    Unavailable,
    RestartRequired,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LinuxAccessSnapshot {
    pub checking: bool,
    pub keyring: KeyringState,
    pub input: CheckState,
    pub network: CheckState,
    pub network_latency_ms: Option<u64>,
}

pub async fn probe_network() -> (CheckState, Option<u64>) {
    let start = Instant::now();
    let url = format!("{}/packs?limit=1", openless_core::MARKETPLACE_BASE_URL);
    match openless_core::net::http()
        .get(url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        Ok(_) => (CheckState::Ready, Some(start.elapsed().as_millis() as u64)),
        Err(_) => (CheckState::Unavailable, None),
    }
}

#[derive(Default)]
struct SessionCache {
    value: Option<(Instant, (KeyringState, CheckState))>,
}
impl SessionCache {
    fn get(
        &mut self,
        now: Instant,
        probe: impl FnOnce() -> (KeyringState, CheckState),
    ) -> (KeyringState, CheckState) {
        if let Some((at, value)) = self.value {
            if now.saturating_duration_since(at) < Duration::from_secs(5) {
                return value;
            }
        }
        let value = probe();
        self.value = Some((now, value));
        value
    }
}
fn session_cache() -> &'static std::sync::Mutex<SessionCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<SessionCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}
pub fn invalidate_status() {
    session_cache().lock().unwrap().value = None;
}
struct ResetStatus;
impl Drop for ResetStatus {
    fn drop(&mut self) {
        invalidate_status();
    }
}
#[cfg(target_os = "linux")]
pub fn probe_session() -> (KeyringState, CheckState) {
    session_cache()
        .lock()
        .unwrap()
        .get(Instant::now(), inspect_session)
}
#[cfg(target_os = "linux")]
fn inspect_session() -> (KeyringState, CheckState) {
    if crate::sandbox_secret::sandboxed() {
        return (
            if crate::sandbox_secret::ready() {
                KeyringState::Ready
            } else {
                KeyringState::Locked
            },
            CheckState::Unknown,
        );
    }
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use dbus::blocking::Connection;

    let Ok(connection) = Connection::new_session() else {
        return (KeyringState::Unavailable, CheckState::Unavailable);
    };
    let bus = connection.with_proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        Duration::from_secs(1),
    );
    let owner = |name: &str| -> Result<String, dbus::Error> {
        let (owner,): (String,) =
            bus.method_call("org.freedesktop.DBus", "GetNameOwner", (name,))?;
        Ok(owner)
    };
    let keyring = match owner("org.freedesktop.secrets") {
        Err(error) if error.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => {
            KeyringState::MissingService
        }
        Err(_) => KeyringState::Unavailable,
        Ok(owner) => {
            let service = connection.with_proxy(
                owner.as_str(),
                "/org/freedesktop/secrets",
                Duration::from_secs(1),
            );
            let alias: Result<(dbus::Path<'static>,), _> =
                service.method_call("org.freedesktop.Secret.Service", "ReadAlias", ("default",));
            match alias {
                Err(_) => KeyringState::Unavailable,
                Ok((path,)) if path == "/" => KeyringState::MissingCollection,
                Ok((path,)) if temporary_collection(&path.to_string()) => {
                    KeyringState::TemporaryVault
                }
                Ok((path,)) => {
                    let collection =
                        connection.with_proxy(owner.as_str(), path, Duration::from_secs(1));
                    let locked: Result<bool, _> =
                        collection.get("org.freedesktop.Secret.Collection", "Locked");
                    match locked {
                        Err(_) => KeyringState::Unavailable,
                        Ok(true) => KeyringState::Locked,
                        Ok(false) => KeyringState::Ready,
                    }
                }
            }
        }
    };
    let input = owner(crate::fcitx5::DESTINATION)
        .ok()
        .and_then(|owner| {
            let addon =
                connection.with_proxy(owner, crate::fcitx5::OBJECT_PATH, Duration::from_secs(1));
            let (xml,): (String,) = addon
                .method_call("org.freedesktop.DBus.Introspectable", "Introspect", ())
                .ok()?;
            Some(input_interface_ready(&xml))
        })
        .unwrap_or(false);
    (
        keyring,
        if input {
            CheckState::Ready
        } else {
            CheckState::Unavailable
        },
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn secret_service_absent() -> Result<bool, openless_core::BackendError> {
    let connection = dbus::blocking::Connection::new_session().map_err(|_| {
        vault_probe_error("Cannot reach the session bus; credential backend was not changed")
    })?;
    let bus = connection.with_proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        Duration::from_secs(1),
    );
    let result: Result<(String,), _> = bus.method_call(
        "org.freedesktop.DBus",
        "GetNameOwner",
        ("org.freedesktop.secrets",),
    );
    match result {
        Ok(_) => Ok(false),
        Err(error) if error.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => {
            let (names,): (Vec<String>,) = bus.method_call("org.freedesktop.DBus", "ListActivatableNames", ())
                .map_err(|_| vault_probe_error("Cannot determine Secret Service activation; credential backend was not changed"))?;
            if names.iter().any(|name| name == "org.freedesktop.secrets") {
                return Ok(false);
            }
            let again: Result<(String,), _> = bus.method_call(
                "org.freedesktop.DBus",
                "GetNameOwner",
                ("org.freedesktop.secrets",),
            );
            match again {
                Ok(_) => Ok(false),
                Err(error) if error.name() == Some("org.freedesktop.DBus.Error.NameHasNoOwner") => {
                    Ok(true)
                }
                Err(_) => Err(vault_probe_error(
                    "Secret Service availability changed; credential backend was not changed",
                )),
            }
        }
        Err(_) => Err(vault_probe_error(
            "Cannot determine Secret Service availability; credential backend was not changed",
        )),
    }
}

#[cfg(target_os = "linux")]
pub(crate) static UNLOCK_PUBLICATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(target_os = "linux")]
pub(crate) struct UnlockCancel(pub(crate) std::sync::Arc<std::sync::atomic::AtomicBool>);
#[cfg(target_os = "linux")]
impl Drop for UnlockCancel {
    fn drop(&mut self) {
        let _publication = UNLOCK_PUBLICATION.lock().unwrap();
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}
#[cfg(target_os = "linux")]
pub async fn unlock_default_vault_async(
    timeout: Duration,
) -> Result<(), openless_core::BackendError> {
    let cancelled = UnlockCancel(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
        false,
    )));
    let flag = cancelled.0.clone();
    tokio::task::spawn_blocking(move || unlock_cancellable(timeout, &flag))
        .await
        .map_err(|_| vault_probe_error("Keyring unlock worker failed"))?
}

pub fn request_desktop_unlock() -> bool {
    static REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if REQUESTED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return false;
    }
    std::thread::Builder::new()
        .name("openless-desktop-unlock".into())
        .spawn(|| {
            let _ = unlock_default_vault(VAULT_UNLOCK_TIMEOUT);
        })
        .is_ok()
}

#[cfg(target_os = "linux")]
pub fn unlock_default_vault(timeout: Duration) -> Result<(), openless_core::BackendError> {
    unlock_cancellable(timeout, &std::sync::atomic::AtomicBool::new(false))
}

#[cfg(target_os = "linux")]
fn unlock_cancellable(
    timeout: Duration,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<(), openless_core::BackendError> {
    static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ACTIVE.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::Busy,
            "A system keyring unlock is already pending",
        ));
    }
    struct Active;
    impl Drop for Active {
        fn drop(&mut self) {
            ACTIVE.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    let _active = Active;
    let _reset = ResetStatus;
    if cancelled.load(std::sync::atomic::Ordering::Acquire) || timeout.is_zero() {
        return Err(vault_unlock_cancelled_error());
    }
    if crate::sandbox_secret::sandboxed() {
        return crate::sandbox_secret::unlock(timeout, cancelled);
    }
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use dbus::blocking::Connection;

    let started = Instant::now();
    let connection = Connection::new_session().map_err(|error| {
        vault_probe_error(&format!(
            "cannot reach the session bus: {}",
            error.message().unwrap_or_default()
        ))
    })?;
    let owner = {
        let bus = connection.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_secs(2),
        );
        let (owner,): (String,) = bus
            .method_call(
                "org.freedesktop.DBus",
                "GetNameOwner",
                ("org.freedesktop.secrets",),
            )
            .map_err(|error| {
                vault_probe_error(&format!(
                    "Secret Service is not running: {}",
                    error.message().unwrap_or_default()
                ))
            })?;
        owner
    };
    let service = connection.with_proxy(
        owner.as_str(),
        "/org/freedesktop/secrets",
        Duration::from_secs(2),
    );
    let (path,): (dbus::Path<'static>,) = service
        .method_call("org.freedesktop.Secret.Service", "ReadAlias", ("default",))
        .map_err(|_| vault_probe_error("Cannot resolve the pinned default vault"))?;
    if path == "/" || temporary_collection(&path.to_string()) {
        return Err(vault_probe_error("A persistent default vault is required"));
    }
    let collection = connection.with_proxy(owner.as_str(), path.clone(), Duration::from_secs(2));
    let locked: bool = collection
        .get("org.freedesktop.Secret.Collection", "Locked")
        .map_err(|error| {
            vault_probe_error(&format!(
                "cannot read the vault lock state: {}",
                error.message().unwrap_or_default()
            ))
        })?;
    if !locked {
        return Ok(());
    }

    if started.elapsed() >= timeout || cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Err(vault_unlock_cancelled_error());
    }
    let outcome: std::sync::Arc<std::sync::Mutex<Option<bool>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let (_unlocked, prompt): (Vec<dbus::Path<'static>>, dbus::Path<'static>) = service
        .method_call(
            "org.freedesktop.Secret.Service",
            "Unlock",
            (vec![path.clone()],),
        )
        .map_err(|error| {
            vault_probe_error(&format!(
                "the unlock request failed: {}",
                error.message().unwrap_or_default()
            ))
        })?;
    if prompt == "/" {
        let locked: bool = collection
            .get("org.freedesktop.Secret.Collection", "Locked")
            .unwrap_or(true);
        return if locked {
            Err(vault_unlock_cancelled_error())
        } else {
            Ok(())
        };
    }
    struct PromptGuard<'a> {
        connection: &'a Connection,
        owner: &'a str,
        path: dbus::Path<'static>,
        armed: bool,
    }
    impl Drop for PromptGuard<'_> {
        fn drop(&mut self) {
            if self.armed {
                let _: Result<(), _> = self
                    .connection
                    .with_proxy(self.owner, self.path.clone(), Duration::from_secs(2))
                    .method_call("org.freedesktop.Secret.Prompt", "Dismiss", ());
            }
        }
    }
    let mut prompt_guard = PromptGuard {
        connection: &connection,
        owner: &owner,
        path: prompt.clone(),
        armed: true,
    };
    {
        let flag = std::sync::Arc::clone(&outcome);
        let rule =
            dbus::message::MatchRule::new_signal("org.freedesktop.Secret.Prompt", "Completed")
                .with_sender(owner.clone())
                .with_path(prompt.clone());
        connection
            .add_match::<std::collections::VecDeque<Box<dyn dbus::arg::RefArg>>, _>(
                rule,
                move |args: std::collections::VecDeque<Box<dyn dbus::arg::RefArg>>,
                      _connection: &Connection,
                      _message: &dbus::Message| {
                    let dismissed = args
                        .front()
                        .and_then(|value| value.as_i64())
                        .map(|value| value != 0)
                        .unwrap_or(false);
                    if let Ok(mut slot) = flag.lock() {
                        *slot = Some(dismissed);
                    }
                    false
                },
            )
            .map_err(|error| {
                vault_probe_error(&format!(
                    "cannot subscribe to the unlock result: {}",
                    error.message().unwrap_or_default()
                ))
            })?;
    }
    let prompt_proxy = connection.with_proxy(owner.as_str(), prompt, Duration::from_secs(2));
    let _: () = prompt_proxy
        .method_call("org.freedesktop.Secret.Prompt", "Prompt", ("",))
        .map_err(|error| {
            vault_probe_error(&format!(
                "cannot show the unlock dialog: {}",
                error.message().unwrap_or_default()
            ))
        })?;

    while started.elapsed() < timeout && !cancelled.load(std::sync::atomic::Ordering::Acquire) {
        let settled = outcome.lock().map(|slot| *slot).unwrap_or(Some(true));
        if settled.is_some() {
            break;
        }
        let _ = connection.process(Duration::from_millis(150));
    }

    let dismissed = outcome.lock().ok().and_then(|slot| *slot);
    prompt_guard.armed = dismissed.is_none();
    let locked: bool = collection
        .get("org.freedesktop.Secret.Collection", "Locked")
        .unwrap_or(true);
    match (dismissed, locked) {
        (Some(false), false) => Ok(()),
        _ => Err(vault_unlock_cancelled_error()),
    }
}

#[cfg(not(target_os = "linux"))]
pub fn unlock_default_vault(_timeout: Duration) -> Result<(), openless_core::BackendError> {
    Err(vault_probe_error("This platform has no Secret Service."))
}

fn temporary_collection(path: &str) -> bool {
    path == "/org/freedesktop/secrets/collection/session"
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_persistent_vault() -> Result<(), openless_core::BackendError> {
    if crate::sandbox_secret::sandboxed() {
        return if crate::sandbox_secret::ready() {
            Ok(())
        } else {
            Err(vault_locked_error())
        };
    }
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use dbus::blocking::Connection;
    let inspect = || -> Result<KeyringState, dbus::Error> {
        let connection = Connection::new_session()?;
        let bus = connection.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_secs(1),
        );
        let (owner,): (String,) = bus.method_call(
            "org.freedesktop.DBus",
            "GetNameOwner",
            ("org.freedesktop.secrets",),
        )?;
        let service = connection.with_proxy(
            owner.as_str(),
            "/org/freedesktop/secrets",
            Duration::from_secs(1),
        );
        let (path,): (dbus::Path<'static>,) =
            service.method_call("org.freedesktop.Secret.Service", "ReadAlias", ("default",))?;
        if path == "/" {
            return Ok(KeyringState::MissingCollection);
        }
        if temporary_collection(&path.to_string()) {
            return Ok(KeyringState::TemporaryVault);
        }
        let collection = connection.with_proxy(owner, path, Duration::from_secs(1));
        let locked: bool = collection.get("org.freedesktop.Secret.Collection", "Locked")?;
        Ok(if locked {
            KeyringState::Locked
        } else {
            KeyringState::Ready
        })
    };
    match inspect() {
        Ok(KeyringState::Ready) => Ok(()),
        Ok(KeyringState::Locked) => Err(vault_locked_error()),
        Ok(KeyringState::TemporaryVault) => Err(openless_core::BackendError::new(openless_core::BackendErrorCode::Persistence,
            "The Secret Service default vault is temporary (session-only). Existing credentials may be in another wallet. Select the original persistent Secret Service vault and restart OpenLess; credentials have not been deleted or migrated.")),
        Ok(_) | Err(_) => Err(openless_core::BackendError::new(openless_core::BackendErrorCode::Persistence,
            "The session Secret Service default vault could not be inspected. Restore the original persistent vault and restart OpenLess; no credentials were changed.")),
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "linux_access_tests.rs"]
mod unlock_tests;

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn cached_status_has_bounded_negative_entries_and_explicit_invalidation() {
        let mut cache = SessionCache::default();
        let now = Instant::now();
        assert_eq!(
            cache
                .get(now, || (KeyringState::MissingService, CheckState::Unknown))
                .0,
            KeyringState::MissingService
        );
        assert_eq!(
            cache.get(now, || panic!("must not poll the vault")).0,
            KeyringState::MissingService
        );
        assert_eq!(
            cache
                .get(now + Duration::from_secs(5), || (
                    KeyringState::Ready,
                    CheckState::Ready
                ))
                .0,
            KeyringState::Ready
        );
        cache.value = None;
        assert_eq!(
            cache
                .get(now, || (KeyringState::Locked, CheckState::Unknown))
                .0,
            KeyringState::Locked
        );
    }
}
#[cfg(not(target_os = "linux"))]
pub fn probe_session() -> (KeyringState, CheckState) {
    (KeyringState::Unavailable, CheckState::Unavailable)
}

#[cfg(target_os = "linux")]
fn input_interface_ready(xml: &str) -> bool {
    let Ok(document) = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return false;
    };
    document.descendants().any(|node| {
        node.has_tag_name("interface")
            && node.attribute("name") == Some(crate::fcitx5::INTERFACE)
            && ["CommitText", "GetSelectionText"].iter().all(|name| {
                node.children().any(|method| {
                    method.has_tag_name("method") && method.attribute("name") == Some(*name)
                })
            })
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn temporary_defaults_are_never_reported_as_persistent_vaults() {
        assert!(temporary_collection(
            "/org/freedesktop/secrets/collection/session"
        ));
        assert!(!temporary_collection(
            "/org/freedesktop/secrets/collection/kdewallet"
        ));
        assert!(!temporary_collection(
            "/org/freedesktop/secrets/collection/login"
        ));
    }

    #[test]
    fn a_dbus_peer_or_wrong_addon_is_not_a_text_service() {
        assert!(!input_interface_ready(
            "<node><interface name='org.freedesktop.DBus.Peer'/></node>"
        ));
        assert!(!input_interface_ready("<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='CommitText'/></interface></node>"));
        assert!(!input_interface_ready("invalid XML"));
        assert!(input_interface_ready("<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='CommitText'/><method name='GetSelectionText'/></interface></node>"));
    }

    #[test]
    fn the_standard_dbus_doctype_does_not_break_the_probe() {
        let xml = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.fcitx.Fcitx.OpenLess1">
    <method name="CommitText"><arg direction="in" type="s"/><arg direction="out" type="b"/></method>
    <method name="GetSelectionText"><arg direction="out" type="s"/></method>
    <signal name="DictationKeyEvent"><arg type="u"/><arg type="u"/><arg type="b"/></signal>
  </interface>
</node>"#;
        assert!(
            input_interface_ready(xml),
            "a DOCTYPE-prefixed reply from fcitx5 must still be understood"
        );
    }

    #[test]
    fn a_locked_vault_reports_a_distinct_retryable_error() {
        let error = super::vault_locked_error();
        assert_eq!(error.code, openless_core::BackendErrorCode::VaultLocked);
        assert_eq!(error.message, super::VAULT_LOCKED_MESSAGE);
        assert!(error.retryable);
        assert_ne!(error.message, super::VAULT_UNLOCK_CANCELLED_MESSAGE);
    }

    #[test]
    fn the_locked_vault_messages_are_localized() {
        for lang in [
            Lang::ZhCn,
            Lang::ZhTw,
            Lang::Ja,
            Lang::Ko,
            Lang::Es,
            Lang::Fr,
            Lang::De,
        ] {
            let locked = crate::provider_error_text(lang, super::VAULT_LOCKED_MESSAGE);
            let cancelled = crate::provider_error_text(lang, super::VAULT_UNLOCK_CANCELLED_MESSAGE);
            assert_ne!(locked, super::VAULT_LOCKED_MESSAGE, "{lang:?}");
            assert_ne!(cancelled, super::VAULT_UNLOCK_CANCELLED_MESSAGE, "{lang:?}");
        }
    }
}
