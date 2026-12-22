use crate::commit_epoch::{CommitEpoch, Ticket};
use dbus::blocking::SyncConnection;
use futures_util::{future::BoxFuture, StreamExt};
use oo7::ashpd::desktop::{
    remote_desktop::{DeviceType, RemoteDesktop},
    PersistMode, Session,
};
use openless_core::{
    ports::{CapturedTextTarget, NoopHostContextAdapter},
    BackendError, BackendErrorCode, DictationContext, InsertOutcome, InsertWriteResult,
    SecretValue, SessionId, TextInserter, TextInsertionSession,
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const API: &str = "org.freedesktop.portal.RemoteDesktop";
struct Live {
    session: Arc<Session<'static, RemoteDesktop<'static>>>,
    path: String,
    owner: String,
    connection: SyncConnection,
    alive: AtomicBool,
    stop: tokio::sync::Notify,
    stored: AtomicBool,
}
struct GrantState<T> {
    live: Option<T>,
    error: bool,
    forgetting: usize,
}
struct GrantProtocol<T> {
    state: Mutex<GrantState<T>>,
    gate: Arc<CommitEpoch>,
}
impl<T> GrantProtocol<T> {
    fn new() -> Self {
        Self {
            state: Mutex::new(GrantState {
                live: None,
                error: false,
                forgetting: 0,
            }),
            gate: CommitEpoch::new(),
        }
    }
    fn begin(&self) -> Result<Ticket, BackendError> {
        let state = self.state.lock().unwrap();
        if state.forgetting != 0 {
            return Err(failure(BackendErrorCode::Busy));
        }
        Ok(self.gate.ticket())
    }
    fn revoke(&self, forget: bool) -> Option<T> {
        let mut state = self.state.lock().unwrap();
        if forget {
            state.forgetting += 1;
        }
        self.gate.invalidate();
        state.live.take()
    }
    fn publish(
        &self,
        ticket: &Ticket,
        live: T,
        write: impl FnOnce(),
        remove: impl FnOnce(),
    ) -> Result<(), BackendError> {
        self.gate.serialized(|| {
            if !ticket.current() {
                return Err(failure(BackendErrorCode::Cancelled));
            }
            write();
            let mut state = self.state.lock().unwrap();
            if !ticket.current() || state.forgetting != 0 {
                drop(state);
                remove();
                return Err(failure(BackendErrorCode::Cancelled));
            }
            state.live = Some(live);
            state.error = false;
            Ok(())
        })
    }
    fn finish_forget<R>(&self, remove: impl FnOnce() -> R) -> R {
        let result = self.gate.serialized(remove);
        self.state.lock().unwrap().forgetting -= 1;
        result
    }
}
fn protocol() -> &'static GrantProtocol<Arc<Live>> {
    static STATE: OnceLock<GrantProtocol<Arc<Live>>> = OnceLock::new();
    STATE.get_or_init(GrantProtocol::new)
}
fn state() -> &'static Mutex<GrantState<Arc<Live>>> {
    &protocol().state
}
impl Drop for Live {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.stop.notify_one();
        let session = self.session.clone();
        crate::sandbox_secret::runtime().spawn(async move {
            let _ = session.close().await;
        });
    }
}
struct Prepared {
    live: Arc<Live>,
    token: Option<SecretValue>,
}
static AUTHORIZING: AtomicBool = AtomicBool::new(false);

fn failure(code: BackendErrorCode) -> BackendError {
    BackendError::new(code,"RemoteDesktop keyboard session is unavailable, revoked or unverified; authorize explicitly in settings. No alternate input was dispatched")
}
fn owner(connection: &SyncConnection) -> Option<String> {
    let result: Result<(String,), _> = connection
        .with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_millis(300),
        )
        .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,));
    result.ok().map(|(owner,)| owner)
}
pub fn status() -> Value {
    let state = state().lock().unwrap();
    json!({"enabled":state.live.as_ref().is_some_and(|live|live.alive.load(Ordering::Acquire)),"authorizing":AUTHORIZING.load(Ordering::Acquire),"restoreTokenStored":state.live.as_ref().is_some_and(|live|live.stored.load(Ordering::Acquire)),"requiresExplicitAuthorization":true,"lastAttemptFailed":state.error})
}
struct Pending(Option<Session<'static, RemoteDesktop<'static>>>);
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(session) = self.0.take() {
            crate::sandbox_secret::runtime().spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}
struct Auth;
impl Drop for Auth {
    fn drop(&mut self) {
        AUTHORIZING.store(false, Ordering::Release);
    }
}
fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && !token.chars().any(char::is_control)
}
fn restore_options(token: Option<&SecretValue>) -> (Option<&str>, PersistMode) {
    (
        token
            .map(SecretValue::expose_secret)
            .filter(|token| valid_token(token)),
        PersistMode::ExplicitlyRevoked,
    )
}
fn persist_token(
    token: Option<SecretValue>,
    write: impl FnOnce(SecretValue) -> Result<(), BackendError>,
    remove: impl FnOnce() -> Result<(), BackendError>,
) -> bool {
    if let Some(token) = token.filter(|token| valid_token(token.expose_secret())) {
        if write(token).is_ok() {
            true
        } else {
            let _ = remove();
            false
        }
    } else {
        let _ = remove();
        false
    }
}
pub fn enable() -> Result<Value, BackendError> {
    if state()
        .lock()
        .unwrap()
        .live
        .as_ref()
        .is_some_and(|live| live.alive.load(Ordering::Acquire))
    {
        return Ok(status());
    }
    if AUTHORIZING.swap(true, Ordering::AcqRel) {
        return Err(failure(BackendErrorCode::Busy));
    }
    let _auth = Auth;
    let ticket = protocol().begin()?;
    let result=crate::sandbox_secret::runtime().block_on(async{
        tokio::select! {
            biased;
            _=ticket.cancelled()=>Err(failure(BackendErrorCode::Cancelled)),
            result=tokio::time::timeout(Duration::from_secs(90),authorize())=>result.map_err(|_|failure(BackendErrorCode::Cancelled)).and_then(|result|result),
        }
    });
    match result {
        Ok(prepared) => {
            let live = prepared.live;
            let published = live.clone();
            protocol().publish(
                &ticket,
                published,
                || {
                    let stored = persist_token(
                        prepared.token,
                        crate::credentials::write_remote_grant,
                        crate::credentials::remove_remote_grant,
                    );
                    live.stored.store(stored, Ordering::Release);
                },
                || {
                    let _ = crate::credentials::remove_remote_grant();
                },
            )?;
            monitor(live);
            drop(_auth);
            Ok(status())
        }
        Err(error) => {
            state().lock().unwrap().error = true;
            Err(error)
        }
    }
}
async fn authorize() -> Result<Prepared, BackendError> {
    let portal: RemoteDesktop<'static> = RemoteDesktop::new()
        .await
        .map_err(|_| failure(BackendErrorCode::Unsupported))?;
    let version: u32 = portal
        .get_property("version")
        .await
        .map_err(|_| failure(BackendErrorCode::Unsupported))?;
    if version < 2
        || !portal
            .available_device_types()
            .await
            .map_err(|_| failure(BackendErrorCode::Unsupported))?
            .contains(DeviceType::Keyboard)
    {
        return Err(failure(BackendErrorCode::Unsupported));
    }
    let connection =
        SyncConnection::new_session().map_err(|_| failure(BackendErrorCode::Unsupported))?;
    let pinned = owner(&connection).ok_or_else(|| failure(BackendErrorCode::Unsupported))?;
    let token = tokio::task::spawn_blocking(crate::credentials::read_remote_grant)
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
    let (token, persist_mode) = restore_options(token.as_ref());
    let session = portal
        .create_session()
        .await
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?;
    let mut pending = Pending(Some(session));
    let session = pending.0.as_ref().unwrap();
    portal
        .select_devices(session, DeviceType::Keyboard.into(), token, persist_mode)
        .await
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?
        .response()
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?;
    let response = portal
        .start(session, None)
        .await
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?
        .response()
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?;
    if !response.devices().contains(DeviceType::Keyboard)
        || owner(&connection).as_deref() != Some(&pinned)
    {
        return Err(failure(BackendErrorCode::PermissionDenied));
    }
    let token = response
        .restore_token()
        .filter(|token| valid_token(token))
        .map(SecretValue::new);
    let path = serde_json::to_value(session)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| failure(BackendErrorCode::Internal))?;
    Ok(Prepared {
        token,
        live: Arc::new(Live {
            session: Arc::new(pending.0.take().unwrap()),
            path,
            owner: pinned,
            connection,
            alive: AtomicBool::new(true),
            stop: Default::default(),
            stored: AtomicBool::new(false),
        }),
    })
}
fn monitor(live: Arc<Live>) {
    let weak = Arc::downgrade(&live);
    let owner_watch = std::thread::Builder::new()
        .name("openless-remote-owner".into())
        .spawn(move || {
            use dbus::blocking::Connection;
            let Ok(connection) = Connection::new_session() else {
                if let Some(live) = weak.upgrade() {
                    live.alive.store(false, Ordering::Release);
                    live.stop.notify_one();
                }
                return;
            };
            let observed = weak.clone();
            let installed = connection.add_match(
                dbus::message::MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
                    .with_sender("org.freedesktop.DBus")
                    .with_path("/org/freedesktop/DBus"),
                move |(name, old, new): (String, String, String), _, _| {
                    if let Some(live) = observed.upgrade() {
                        if name == DEST && old == live.owner && new != live.owner {
                            live.alive.store(false, Ordering::Release);
                            live.stop.notify_one();
                        }
                    }
                    true
                },
            );
            if installed.is_err() {
                if let Some(live) = weak.upgrade() {
                    live.alive.store(false, Ordering::Release);
                    live.stop.notify_one();
                }
                return;
            }
            while weak
                .upgrade()
                .is_some_and(|live| live.alive.load(Ordering::Acquire))
            {
                if connection.process(Duration::from_millis(250)).is_err() {
                    if let Some(live) = weak.upgrade() {
                        live.alive.store(false, Ordering::Release);
                        live.stop.notify_one();
                    }
                    break;
                }
            }
        });
    if owner_watch.is_err() {
        live.alive.store(false, Ordering::Release);
        live.stop.notify_one();
    }
    crate::sandbox_secret::runtime().spawn(async move {
        if let Ok(mut closed) = live.session.receive_closed().await {
            tokio::select! {_=closed.next()=>{},_=live.stop.notified()=>{}}
        }
        live.alive.store(false, Ordering::Release);
        let _ = live.session.close().await;
    });
}
fn retire(live: Option<Arc<Live>>) {
    if let Some(live) = live {
        live.alive.store(false, Ordering::Release);
        live.stop.notify_one();
    }
}
pub fn suspend() {
    if let Some(live) = protocol().revoke(false) {
        live.alive.store(false, Ordering::Release);
        live.stop.notify_one();
    }
}
pub fn disable() -> Result<(), BackendError> {
    retire(protocol().revoke(true));
    protocol().finish_forget(crate::credentials::remove_remote_grant)
}
/// Startup restore: reuse a previously granted keyboard session without
/// showing a permission dialog. The user must have authorized once already;
/// otherwise this reports `Unsupported` and the UI keeps the explicit button.
pub fn restore() -> Result<Value, BackendError> {
    if state()
        .lock()
        .unwrap()
        .live
        .as_ref()
        .is_some_and(|live| live.alive.load(Ordering::Acquire))
    {
        return Ok(status());
    }
    let granted = crate::credentials::read_remote_grant()
        .ok()
        .flatten()
        .is_some_and(|token| valid_token(token.expose_secret()));
    if !granted {
        return Err(failure(BackendErrorCode::Unsupported));
    }
    enable()
}
fn symbols(text: &str) -> Result<Vec<i32>, BackendError> {
    if text.chars().count() > 4096 || text.chars().any(char::is_control) {
        return Err(failure(BackendErrorCode::Unsupported));
    }
    Ok(text
        .chars()
        .map(|c| {
            if (c as u32) <= 255 {
                c as i32
            } else {
                (0x01000000u32 | c as u32) as i32
            }
        })
        .collect())
}
fn notify(live: &Live, symbol: i32, pressed: bool) -> Result<(), BackendError> {
    let path = dbus::Path::new(live.path.clone())
        .map_err(|_| failure(BackendErrorCode::OutcomeUnknown))?;
    let result: Result<(), _> = live
        .connection
        .with_proxy(live.owner.clone(), PATH, Duration::from_millis(300))
        .method_call(
            API,
            "NotifyKeyboardKeysym",
            (
                path,
                dbus::arg::PropMap::new(),
                symbol,
                if pressed { 1u32 } else { 0u32 },
            ),
        );
    result.map_err(|_| failure(BackendErrorCode::OutcomeUnknown))
}
fn live_session() -> Option<Arc<Live>> {
    state()
        .lock()
        .unwrap()
        .live
        .clone()
        .filter(|live| live.alive.load(Ordering::Acquire))
}
pub(crate) fn capture(access: &crate::TextAccess) -> Option<CapturedTextTarget> {
    let live = live_session()?;
    let target = access.capture_keyboard().ok()?;
    Some(CapturedTextTarget {
        inserter: Arc::new(Frozen {
            live,
            target: Arc::new(target),
        }),
        host_context: Arc::new(NoopHostContextAdapter),
    })
}

/// Last-resort synthetic Ctrl+V route: write the text to the system
/// clipboard, then dispatch Ctrl+V keysyms through the authorized
/// RemoteDesktop keyboard session. Requires a live portal session; the
/// keysyms themselves are inert without one, so this never injects when
/// the portal is unauthorized. Clipboard is snapshotted and restored when
/// the session context asks for it (handled by caller via finish outcome).
pub(crate) fn capture_synthetic_paste(access: &crate::TextAccess) -> Option<CapturedTextTarget> {
    let live = live_session()?;
    // Portal authorization alone cannot prove the destination or selection.
    let keyboard = access.capture_keyboard().ok()?;
    Some(CapturedTextTarget {
        inserter: Arc::new(PasteFrozen {
            live,
            target: Arc::new(keyboard),
        }),
        host_context: Arc::new(NoopHostContextAdapter),
    })
}
struct PasteFrozen {
    live: Arc<Live>,
    target: Arc<crate::text_access::KeyboardTarget>,
}
const KEYSYM_CTRL_L: i32 = 0xffe3;
const KEYSYM_V: i32 = 0x76;
fn paste_keysyms() -> [(i32, bool); 4] {
    [
        (KEYSYM_CTRL_L, true),
        (KEYSYM_V, true),
        (KEYSYM_V, false),
        (KEYSYM_CTRL_L, false),
    ]
}
impl TextInserter for PasteFrozen {
    fn begin(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session = PasteSession {
            follow_cursor: context.insertion.insert_at_current_cursor,
            live: self.live.clone(),
            target: self.target.clone(),
            done: Arc::default(),
            cancelled: Arc::default(),
        };
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
    }
}
struct PasteSession {
    follow_cursor: bool,
    live: Arc<Live>,
    target: Arc<crate::text_access::KeyboardTarget>,
    done: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}
impl TextInsertionSession for PasteSession {
    fn supports_streaming(&self) -> bool { false }
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Ok(InsertWriteResult { written_chars: 0 }) })
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::copy_to_system_clipboard(&text))
                .await
                .map_err(|_| failure(BackendErrorCode::OutcomeUnknown))??;
            Ok(())
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let live = self.live.clone();
        let target = self.target.clone();
        let done = self.done.clone();
        let cancelled = self.cancelled.clone();
        let follow = self.follow_cursor;
        Box::pin(async move {
            if done.swap(true, Ordering::AcqRel) { return Err(failure(BackendErrorCode::InvalidState)); }
            tokio::task::spawn_blocking(move || {
                let target = target.prepare(&text, follow)?;
                // Clipboard first: a lost clipboard write is a definite
                // non-write (Unsupported) so the router does not duplicate.
                crate::clipboard_fallback::copy_to_system_clipboard(&text)
                    .map_err(|_| failure(BackendErrorCode::Unsupported))?;
                let mut dispatched = false;
                for (symbol, pressed) in paste_keysyms() {
                    if pressed && target.validate(&text).is_err() {
                        if dispatched {
                            let _ = notify(&live, KEYSYM_CTRL_L, false);
                            return Err(failure(BackendErrorCode::OutcomeUnknown));
                        }
                        return Err(failure(BackendErrorCode::InvalidState));
                    }
                    if cancelled.load(Ordering::Acquire) || !live.alive.load(Ordering::Acquire)
                        || crate::session_lifecycle::capture_blocked()
                        || owner(&live.connection).as_deref() != Some(&live.owner) {
                        return Err(failure(if dispatched { BackendErrorCode::OutcomeUnknown } else { BackendErrorCode::InvalidState }));
                    }
                    let r = notify(&live, symbol, pressed);
                    dispatched = true;
                    r?;
                }
                let deadline = Instant::now() + Duration::from_millis(300);
                loop {
                    if target.verifies(&text) { break; }
                    if Instant::now() >= deadline { return Err(failure(BackendErrorCode::OutcomeUnknown)); }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(InsertOutcome::PasteSent)
            }).await.map_err(|_| failure(BackendErrorCode::OutcomeUnknown))?
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        self.done.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}
struct Frozen {
    live: Arc<Live>,
    target: Arc<crate::text_access::KeyboardTarget>,
}
impl TextInserter for Frozen {
    fn begin(
        &self,
        _: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session = KeyboardSession {
            follow_cursor: context.insertion.insert_at_current_cursor,
            live: self.live.clone(),
            target: self.target.clone(),
            done: Arc::default(),
            cancelled: Arc::default(),
        };
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
    }
}
struct KeyboardSession {
    follow_cursor: bool,
    live: Arc<Live>,
    target: Arc<crate::text_access::KeyboardTarget>,
    done: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}
impl TextInsertionSession for KeyboardSession {
    fn supports_streaming(&self) -> bool {
        false
    }
    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Ok(InsertWriteResult { written_chars: 0 }) })
    }
    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || crate::copy_to_system_clipboard(&text))
                .await
                .map_err(|_| failure(BackendErrorCode::OutcomeUnknown))??;
            Ok(())
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let live = self.live.clone();
        let target = self.target.clone();
        let done = self.done.clone();
        let cancelled = self.cancelled.clone();
        let follow = self.follow_cursor;
        Box::pin(async move {
            if done.swap(true, Ordering::AcqRel) {
                return Err(failure(BackendErrorCode::InvalidState));
            }
            let symbols = symbols(&text)?;
            tokio::task::spawn_blocking(move || {
                let target = target.prepare(&text, follow)?;
                let mut dispatched = false;
                let effect_deadline = Instant::now() + Duration::from_secs(5);
                for symbol in symbols {
                    if cancelled.load(Ordering::Acquire)
                        || !live.alive.load(Ordering::Acquire)
                        || !target.focused()
                        || crate::session_lifecycle::capture_blocked()
                        || owner(&live.connection).as_deref() != Some(&live.owner)
                        || Instant::now() >= effect_deadline
                    {
                        return Err(failure(if dispatched {
                            BackendErrorCode::OutcomeUnknown
                        } else {
                            BackendErrorCode::InvalidState
                        }));
                    }
                    let down = notify(&live, symbol, true);
                    dispatched = true;
                    let up = notify(&live, symbol, false);
                    down?;
                    up?;
                }
                let deadline = Instant::now() + Duration::from_millis(300);
                loop {
                    if target.verifies(&text) {
                        return Ok(InsertOutcome::Inserted);
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(failure(BackendErrorCode::OutcomeUnknown))
            })
            .await
            .map_err(|_| failure(BackendErrorCode::OutcomeUnknown))?
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.cancelled.store(true, Ordering::Release);
        self.done.store(true, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistent_grants_rotate_restore_tokens_and_clear_nonpersistent_grants() {
        let vault = Mutex::new(None::<SecretValue>);
        let save = |value| {
            *vault.lock().unwrap() = Some(value);
            Ok(())
        };
        let remove = || {
            *vault.lock().unwrap() = None;
            Ok(())
        };
        for value in ["first-grant", "rotated-grant"] {
            assert!(persist_token(Some(SecretValue::new(value)), save, remove));
            let saved = vault.lock().unwrap();
            let (token, mode) = restore_options(saved.as_ref());
            assert_eq!(token, Some(value));
            assert!(matches!(mode, PersistMode::ExplicitlyRevoked));
        }
        assert!(!persist_token(None, save, remove));
        assert!(vault.lock().unwrap().is_none());
        assert!(!persist_token(
            Some(SecretValue::new("bad\n")),
            save,
            remove
        ));
        assert!(restore_options(Some(&SecretValue::new("bad\n")))
            .0
            .is_none());
        *vault.lock().unwrap() = Some(SecretValue::new("consumed-grant"));
        assert!(!persist_token(
            Some(SecretValue::new("valid")),
            |_| Err(failure(BackendErrorCode::Persistence)),
            remove
        ));
        assert!(vault.lock().unwrap().is_none());
    }
    #[test]
    fn late_authorization_cannot_publish_after_suspend() {
        let protocol = GrantProtocol::<u8>::new();
        let ticket = protocol.begin().unwrap();
        protocol.revoke(false);
        assert!(protocol
            .publish(
                &ticket,
                7,
                || panic!("revoked preparation must not write a token"),
                || {}
            )
            .is_err());
        assert!(protocol.state.lock().unwrap().live.is_none());
    }
    #[test]
    fn forget_drains_paused_token_write_and_prevents_resurrection() {
        use std::sync::mpsc;
        let protocol = Arc::new(GrantProtocol::<u8>::new());
        let ticket = protocol.begin().unwrap();
        let cancelled = ticket.clone();
        let vault = Arc::new(Mutex::new(None));
        let (entered, ready) = mpsc::channel();
        let (release, paused) = mpsc::channel();
        let writer_protocol = protocol.clone();
        let writer_vault = vault.clone();
        let rollback = vault.clone();
        let writer = std::thread::spawn(move || {
            writer_protocol.publish(
                &ticket,
                1,
                || {
                    entered.send(()).unwrap();
                    paused.recv().unwrap();
                    *writer_vault.lock().unwrap() = Some("late-token");
                },
                || {
                    *rollback.lock().unwrap() = None;
                },
            )
        });
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        protocol.revoke(true);
        assert!(!cancelled.current());
        assert!(protocol.begin().is_err());
        let (done, finished) = mpsc::channel();
        let delete_protocol = protocol.clone();
        let deleted = vault.clone();
        let delete = std::thread::spawn(move || {
            delete_protocol.finish_forget(|| {
                *deleted.lock().unwrap() = None;
                done.send(()).unwrap();
            })
        });
        assert!(finished.recv_timeout(Duration::from_millis(30)).is_err());
        release.send(()).unwrap();
        assert!(writer.join().unwrap().is_err());
        finished.recv_timeout(Duration::from_secs(1)).unwrap();
        delete.join().unwrap();
        assert!(vault.lock().unwrap().is_none());
        assert!(protocol.state.lock().unwrap().live.is_none());
        let fresh = protocol.begin().unwrap();
        protocol.publish(&fresh, 2, || {}, || {}).unwrap();
        assert_eq!(protocol.state.lock().unwrap().live, Some(2));
    }
    #[test]
    fn revocation_between_final_validation_and_publication_is_ordered() {
        use std::sync::mpsc;
        let protocol = Arc::new(GrantProtocol::<u8>::new());
        let ticket = protocol.begin().unwrap();
        let (entered, ready) = mpsc::channel();
        let (release, paused) = mpsc::channel();
        let worker = protocol.clone();
        let thread = std::thread::spawn(move || {
            worker.publish(
                &ticket,
                9,
                || {
                    entered.send(()).unwrap();
                    paused.recv().unwrap();
                },
                || {},
            )
        });
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(protocol.revoke(false).is_none());
        release.send(()).unwrap();
        assert!(thread.join().unwrap().is_err());
        assert!(protocol.state.lock().unwrap().live.is_none());
    }
    #[test]
    fn unicode_keyboard_is_not_evdev_or_control_sequence_injection() {
        assert_eq!(symbols("A🙂").unwrap(), vec![65, 0x0101f642]);
        for value in ["\n", "a\tb", "\0"] {
            assert!(symbols(value).is_err());
        }
        assert!(symbols(&"x".repeat(4097)).is_err());
    }
    #[test]
    fn synthetic_paste_keysyms_are_ctrl_v_press_release() {
        assert_eq!(paste_keysyms(), [(0xffe3, true), (0x76, true), (0x76, false), (0xffe3, false)]);
    }
    #[test]
    fn tokens_are_bounded_and_status_never_authorizes() {
        assert!(!valid_token(""));
        assert!(!valid_token("secret\n"));
        assert!(!valid_token(&"x".repeat(4097)));
        assert!(valid_token("opaque-grant"));
        assert_eq!(status()["enabled"], false);
        assert_eq!(status()["requiresExplicitAuthorization"], true);
    }
}
