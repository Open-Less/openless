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
    revision: u64,
}

impl SessionCache {
    fn fresh(&self, now: Instant) -> Option<(KeyringState, CheckState)> {
        self.value
            .filter(|(at, _)| now.saturating_duration_since(*at) < Duration::from_secs(5))
            .map(|(_, state)| state)
    }

    fn invalidate(&mut self) {
        self.value = None;
        self.revision = self.revision.wrapping_add(1);
    }
}

fn session_cache() -> &'static std::sync::Mutex<SessionCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<SessionCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn invalidate_status() {
    session_cache().lock().unwrap().invalidate();
}

struct ResetStatus;
impl Drop for ResetStatus {
    fn drop(&mut self) {
        invalidate_status();
    }
}

#[cfg(target_os = "linux")]
pub fn probe_session() -> (KeyringState, CheckState) {
    let now = Instant::now();
    let revision = {
        let mut cache = session_cache().lock().unwrap();
        if let Some(state) = cache.fresh(now) {
            return state;
        }
        // A late response may not override a probe begun more recently.
        cache.revision = cache.revision.wrapping_add(1);
        cache.revision
    };
    let state = if crate::sandbox_secret::sandboxed() {
        let ready = crate::sandbox_secret::ready();
        (
            if ready {
                KeyringState::Ready
            } else {
                KeyringState::Locked
            },
            CheckState::Unknown,
        )
    } else {
        crate::passive_secret::status()
    };
    let mut cache = session_cache().lock().unwrap();
    if cache.revision == revision {
        cache.value = Some((now, state));
    }
    state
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
const UNLOCK_CALL_MAX_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(target_os = "linux")]
const UNLOCK_POLL_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(target_os = "linux")]
const UNLOCK_DISMISS_TIMEOUT: Duration = Duration::from_millis(150);

#[cfg(target_os = "linux")]
enum UnlockCallError {
    CancelledOrTimedOut,
    Disconnected,
    Remote(dbus::Error),
    Protocol,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptOutcome {
    Completed { dismissed: bool },
    OwnerGone,
}

#[cfg(target_os = "linux")]
struct UnlockSession<'a> {
    connection: dbus::blocking::Connection,
    deadline: Instant,
    cancelled: &'a std::sync::atomic::AtomicBool,
    prompt: Option<(String, dbus::Path<'static>)>,
    prompt_armed: bool,
    prompt_outcome: Option<PromptOutcome>,
}

#[cfg(target_os = "linux")]
impl<'a> UnlockSession<'a> {
    fn new(
        connection: dbus::blocking::Connection,
        deadline: Instant,
        cancelled: &'a std::sync::atomic::AtomicBool,
    ) -> Self {
        Self {
            connection,
            deadline,
            cancelled,
            prompt: None,
            prompt_armed: false,
            prompt_outcome: None,
        }
    }

    fn handle_incoming(&mut self, msg: &dbus::Message) -> Result<(), UnlockCallError> {
        match msg.msg_type() {
            dbus::MessageType::Signal => {
                let iface = msg.interface();
                let member = msg.member();
                if iface.as_deref() == Some("org.freedesktop.DBus.Local")
                    && member.as_deref() == Some("Disconnected")
                {
                    return Err(UnlockCallError::Disconnected);
                }
                if let Some((owner, prompt_path)) = self.prompt.as_ref() {
                    if iface.as_deref() == Some("org.freedesktop.Secret.Prompt")
                        && member.as_deref() == Some("Completed")
                        && msg.sender().as_deref() == Some(owner.as_str())
                        && msg.path().as_deref() == Some(&**prompt_path)
                    {
                        let dismissed = msg.get1::<bool>().unwrap_or(false);
                        self.prompt_outcome = Some(PromptOutcome::Completed { dismissed });
                    } else if iface.as_deref() == Some("org.freedesktop.DBus")
                        && member.as_deref() == Some("NameOwnerChanged")
                        && msg.sender().as_deref() == Some("org.freedesktop.DBus")
                        && msg.path().as_deref() == Some("/org/freedesktop/DBus")
                    {
                        if let Ok((name, _old_owner, new_owner)) = msg.read3::<&str, &str, &str>() {
                            if name == owner.as_str()
                                && new_owner.is_empty()
                                && self.prompt_outcome.is_none()
                            {
                                self.prompt_outcome = Some(PromptOutcome::OwnerGone);
                            }
                        }
                    }
                }
            }
            dbus::MessageType::MethodCall => {
                if let Some(reply) = dbus::channel::default_reply(msg) {
                    let _ = self.connection.channel().send(reply);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn call_message<R: dbus::arg::ReadAll>(
        &mut self,
        message: dbus::Message,
        call_deadline: Instant,
        cancelled: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<R, UnlockCallError> {
        if cancelled.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
            return Err(UnlockCallError::CancelledOrTimedOut);
        }
        if call_deadline.saturating_duration_since(Instant::now()) < Duration::from_millis(1) {
            return Err(UnlockCallError::CancelledOrTimedOut);
        }
        if !self.connection.channel().is_connected() {
            return Err(UnlockCallError::Disconnected);
        }
        let serial = self
            .connection
            .channel()
            .send(message)
            .map_err(|()| UnlockCallError::Disconnected)?;

        loop {
            while let Some(mut incoming) = self.connection.channel().pop_message() {
                if incoming.get_reply_serial() == Some(serial) {
                    incoming.as_result().map_err(UnlockCallError::Remote)?;
                    return R::read(&mut incoming.iter_init())
                        .map_err(|_| UnlockCallError::Protocol);
                }
                self.handle_incoming(&incoming)?;
            }
            if !self.connection.channel().is_connected() {
                return Err(UnlockCallError::Disconnected);
            }
            if cancelled.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
                return Err(UnlockCallError::CancelledOrTimedOut);
            }
            let remaining = call_deadline.saturating_duration_since(Instant::now());
            if remaining < Duration::from_millis(1) {
                return Err(UnlockCallError::CancelledOrTimedOut);
            }
            let step = remaining.min(UNLOCK_POLL_INTERVAL);
            if self.connection.channel().read_write(Some(step)).is_err() {
                while let Some(mut incoming) = self.connection.channel().pop_message() {
                    if incoming.get_reply_serial() == Some(serial) {
                        incoming.as_result().map_err(UnlockCallError::Remote)?;
                        return R::read(&mut incoming.iter_init())
                            .map_err(|_| UnlockCallError::Protocol);
                    }
                    self.handle_incoming(&incoming)?;
                }
                return Err(UnlockCallError::Disconnected);
            }
        }
    }

    fn call<R: dbus::arg::ReadAll, A: dbus::arg::AppendAll>(
        &mut self,
        destination: &str,
        path: &dbus::Path<'_>,
        interface: &str,
        member: &str,
        args: A,
    ) -> Result<R, UnlockCallError> {
        let dest =
            dbus::strings::BusName::new(destination).map_err(|_| UnlockCallError::Protocol)?;
        let iface =
            dbus::strings::Interface::new(interface).map_err(|_| UnlockCallError::Protocol)?;
        let method = dbus::strings::Member::new(member).map_err(|_| UnlockCallError::Protocol)?;
        let mut message = dbus::Message::method_call(&dest, path, &iface, &method);
        message.set_auto_start(false);
        message.append_all(args);
        let call_deadline = (Instant::now() + UNLOCK_CALL_MAX_TIMEOUT).min(self.deadline);
        self.call_message(message, call_deadline, Some(self.cancelled))
    }

    fn collection_locked(
        &mut self,
        owner: &str,
        path: &dbus::Path<'_>,
    ) -> Result<bool, UnlockCallError> {
        let (dbus::arg::Variant(locked),): (dbus::arg::Variant<bool>,) = self.call(
            owner,
            path,
            "org.freedesktop.DBus.Properties",
            "Get",
            ("org.freedesktop.Secret.Collection", "Locked"),
        )?;
        Ok(locked)
    }

    fn wait_for_prompt(&mut self) -> Result<PromptOutcome, UnlockCallError> {
        loop {
            if let Some(outcome) = self.prompt_outcome {
                return Ok(outcome);
            }
            while let Some(incoming) = self.connection.channel().pop_message() {
                self.handle_incoming(&incoming)?;
                if let Some(outcome) = self.prompt_outcome {
                    return Ok(outcome);
                }
            }
            if !self.connection.channel().is_connected() {
                return Err(UnlockCallError::Disconnected);
            }
            if self.cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return Err(UnlockCallError::CancelledOrTimedOut);
            }
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining < Duration::from_millis(1) {
                return Err(UnlockCallError::CancelledOrTimedOut);
            }
            let step = remaining.min(UNLOCK_POLL_INTERVAL);
            if self.connection.channel().read_write(Some(step)).is_err() {
                while let Some(incoming) = self.connection.channel().pop_message() {
                    self.handle_incoming(&incoming)?;
                    if let Some(outcome) = self.prompt_outcome {
                        return Ok(outcome);
                    }
                }
                return Err(UnlockCallError::Disconnected);
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for UnlockSession<'_> {
    fn drop(&mut self) {
        if !self.prompt_armed
            || self.prompt_outcome.is_some()
            || !self.connection.channel().is_connected()
        {
            return;
        }
        let Some((owner, path)) = self.prompt.clone() else {
            return;
        };
        let Ok(dest) = dbus::strings::BusName::new(&owner) else {
            return;
        };
        let Ok(iface) = dbus::strings::Interface::new("org.freedesktop.Secret.Prompt") else {
            return;
        };
        let Ok(method) = dbus::strings::Member::new("Dismiss") else {
            return;
        };
        let mut message = dbus::Message::method_call(&dest, &path, &iface, &method);
        message.set_auto_start(false);
        let _: Result<(), _> =
            self.call_message(message, Instant::now() + UNLOCK_DISMISS_TIMEOUT, None);
    }
}

#[cfg(target_os = "linux")]
fn map_unlock_error(error: UnlockCallError, context: &str) -> openless_core::BackendError {
    match error {
        UnlockCallError::CancelledOrTimedOut => vault_unlock_cancelled_error(),
        UnlockCallError::Disconnected => {
            vault_probe_error("Session bus disconnected during keyring unlock")
        }
        UnlockCallError::Remote(error) => vault_probe_error(&format!(
            "{context}: {}",
            error.message().unwrap_or_default()
        )),
        UnlockCallError::Protocol => vault_probe_error(context),
    }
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

    let deadline = Instant::now() + timeout;
    let connection = match crate::session_bus::connect_private(deadline, Some(cancelled)) {
        Ok(connection) => connection,
        Err(crate::session_bus::ConnectError::CancelledOrTimedOut) => {
            return Err(vault_unlock_cancelled_error());
        }
        Err(crate::session_bus::ConnectError::NoAddress) => {
            return Err(vault_probe_error(
                "cannot reach the session bus: no local session bus is available",
            ));
        }
        Err(crate::session_bus::ConnectError::Failed) => {
            return Err(vault_probe_error("cannot reach the session bus"));
        }
    };

    let mut session = UnlockSession::new(connection, deadline, cancelled);
    let bus_path =
        dbus::Path::new("/org/freedesktop/DBus").map_err(|_| vault_probe_error("invalid path"))?;
    let (owner,): (String,) = session
        .call(
            "org.freedesktop.DBus",
            &bus_path,
            "org.freedesktop.DBus",
            "GetNameOwner",
            ("org.freedesktop.secrets",),
        )
        .map_err(|error| map_unlock_error(error, "Secret Service is not running"))?;

    let secrets_path = dbus::Path::new("/org/freedesktop/secrets")
        .map_err(|_| vault_probe_error("invalid path"))?;
    let (path,): (dbus::Path<'static>,) = session
        .call(
            &owner,
            &secrets_path,
            "org.freedesktop.Secret.Service",
            "ReadAlias",
            ("default",),
        )
        .map_err(|error| match error {
            UnlockCallError::CancelledOrTimedOut => vault_unlock_cancelled_error(),
            UnlockCallError::Disconnected => {
                vault_probe_error("Session bus disconnected during keyring unlock")
            }
            UnlockCallError::Remote(_) | UnlockCallError::Protocol => {
                vault_probe_error("Cannot resolve the pinned default vault")
            }
        })?;
    if path == "/" || temporary_collection(&path) {
        return Err(vault_probe_error("A persistent default vault is required"));
    }

    let locked = session
        .collection_locked(&owner, &path)
        .map_err(|error| map_unlock_error(error, "cannot read the vault lock state"))?;
    if !locked {
        return Ok(());
    }

    let (_unlocked, prompt): (Vec<dbus::Path<'static>>, dbus::Path<'static>) = session
        .call(
            &owner,
            &secrets_path,
            "org.freedesktop.Secret.Service",
            "Unlock",
            (vec![path.clone()],),
        )
        .map_err(|error| map_unlock_error(error, "the unlock request failed"))?;
    if prompt == "/" {
        let locked = session
            .collection_locked(&owner, &path)
            .map_err(|error| map_unlock_error(error, "cannot read the vault lock state"))?;
        return if locked {
            Err(vault_unlock_cancelled_error())
        } else {
            Ok(())
        };
    }

    session.prompt = Some((owner.clone(), prompt.clone()));
    session.prompt_armed = true;

    let completed_rule =
        dbus::message::MatchRule::new_signal("org.freedesktop.Secret.Prompt", "Completed")
            .with_sender(owner.clone())
            .with_path(prompt.clone())
            .match_str();
    let owner_rule = format!(
        "type='signal',sender='org.freedesktop.DBus',path='/org/freedesktop/DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{owner}'"
    );
    for rule in [&completed_rule, &owner_rule] {
        if let Err(error) = session.call::<(), _>(
            "org.freedesktop.DBus",
            &bus_path,
            "org.freedesktop.DBus",
            "AddMatch",
            (rule.as_str(),),
        ) {
            if matches!(error, UnlockCallError::Disconnected) {
                session.prompt_armed = false;
            }
            return Err(map_unlock_error(
                error,
                "cannot subscribe to the unlock result",
            ));
        }
    }

    if let Err(error) = session.call::<(), _>(
        &owner,
        &prompt,
        "org.freedesktop.Secret.Prompt",
        "Prompt",
        ("",),
    ) {
        let owner_gone = match &error {
            UnlockCallError::Disconnected => true,
            UnlockCallError::Remote(dbus_error) => matches!(
                dbus_error.name(),
                Some(
                    "org.freedesktop.DBus.Error.ServiceUnknown"
                        | "org.freedesktop.DBus.Error.NameHasNoOwner"
                )
            ),
            UnlockCallError::CancelledOrTimedOut | UnlockCallError::Protocol => false,
        };
        if owner_gone {
            session.prompt_armed = false;
        }
        return Err(map_unlock_error(error, "cannot show the unlock dialog"));
    }

    match session.wait_for_prompt() {
        Ok(PromptOutcome::Completed { dismissed }) => {
            session.prompt_armed = false;
            if dismissed {
                return Err(vault_unlock_cancelled_error());
            }
        }
        Ok(PromptOutcome::OwnerGone) => {
            session.prompt_armed = false;
            return Err(vault_probe_error(
                "Secret Service disconnected during keyring unlock",
            ));
        }
        Err(UnlockCallError::Disconnected) => {
            session.prompt_armed = false;
            return Err(vault_probe_error(
                "Session bus disconnected during keyring unlock",
            ));
        }
        Err(
            UnlockCallError::CancelledOrTimedOut
            | UnlockCallError::Remote(_)
            | UnlockCallError::Protocol,
        ) => {
            return Err(vault_unlock_cancelled_error());
        }
    }

    let locked = session
        .collection_locked(&owner, &path)
        .map_err(|error| map_unlock_error(error, "cannot read the vault lock state"))?;
    if locked {
        Err(vault_unlock_cancelled_error())
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
pub fn unlock_default_vault(_timeout: Duration) -> Result<(), openless_core::BackendError> {
    Err(vault_probe_error("This platform has no Secret Service."))
}

pub(crate) fn temporary_collection(path: &str) -> bool {
    path == "/org/freedesktop/secrets/collection/session"
}

#[cfg(all(test, target_os = "linux"))]
mod unlock_tests;

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn negative_entries_expire_and_unlock_invalidates_immediately() {
        let mut cache = SessionCache::default();
        let now = Instant::now();
        let state = (KeyringState::MissingService, CheckState::Unknown);
        cache.value = Some((now, state));
        assert_eq!(cache.fresh(now), Some(state));
        assert!(cache.fresh(now + Duration::from_secs(5)).is_none());
        let previous = cache.revision;
        cache.invalidate();
        assert!(cache.fresh(now).is_none());
        assert_ne!(cache.revision, previous);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn probe_session() -> (KeyringState, CheckState) {
    (KeyringState::Unavailable, CheckState::Unavailable)
}

#[cfg(target_os = "linux")]
pub(crate) fn input_interface_ready(xml: &str) -> bool {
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
            && crate::fcitx5::dictation_protocol(node)
            && ["CancelDictationTarget", "GetSelectionText"]
                .iter()
                .all(|name| {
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
        assert!(!input_interface_ready("<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='CaptureFocusedDictationTarget'/><method name='CommitDictationTarget'/><method name='CancelDictationTarget'/></interface></node>"));
        assert!(!input_interface_ready("<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='GetSelectionText'/><method name='CommitDictationTarget'/></interface></node>"));
        assert!(!input_interface_ready("invalid XML"));
        assert!(input_interface_ready("<node><interface name='org.fcitx.Fcitx.OpenLess1'><method name='CaptureFocusedDictationTarget'><arg type='s'/><arg direction='out' type='i'/></method><method name='CommitDictationTarget'><arg type='s'/><arg type='s'/><arg direction='out' type='i'/></method><method name='CancelDictationTarget'/><method name='GetSelectionText'/></interface></node>"));
    }

    #[test]
    fn the_standard_dbus_doctype_does_not_break_the_probe() {
        let xml = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.fcitx.Fcitx.OpenLess1">
    <method name="CaptureFocusedDictationTarget"><arg direction="in" type="s"/><arg direction="out" type="i"/></method>
    <method name="CommitDictationTarget"><arg direction="in" type="s"/><arg direction="in" type="s"/><arg direction="out" type="i"/></method>
    <method name="CancelDictationTarget"><arg direction="in" type="s"/><arg direction="out" type="b"/></method>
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
