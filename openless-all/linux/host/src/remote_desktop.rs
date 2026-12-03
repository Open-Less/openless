//! Explicit RemoteDesktop Portal v2 keyboard sessions. Cached status never
//! authorizes, restores or polls the portal. Data-plane calls pin a unique
//! owner and require a live, non-sensitive AT-SPI text/caret proof.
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
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const API: &str = "org.freedesktop.portal.RemoteDesktop";
struct Live {
    session: Session<'static, RemoteDesktop<'static>>,
    path: String,
    owner: String,
    connection: SyncConnection,
    alive: AtomicBool,
    stop: tokio::sync::Notify,
    stored: bool,
}
#[derive(Default)]
struct State {
    live: Option<Arc<Live>>,
    error: bool,
}
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}
static AUTHORIZING: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(0);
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
    json!({"enabled":state.live.as_ref().is_some_and(|live|live.alive.load(Ordering::Acquire)),"authorizing":AUTHORIZING.load(Ordering::Acquire),"restoreTokenStored":state.live.as_ref().is_some_and(|live|live.stored),"requiresExplicitAuthorization":true,"lastAttemptFailed":state.error})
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
    let epoch = EPOCH.load(Ordering::Acquire);
    let result=crate::sandbox_secret::runtime().block_on(async{
  tokio::select! {
   result=tokio::time::timeout(Duration::from_secs(90),authorize())=>result.map_err(|_|failure(BackendErrorCode::Cancelled)).and_then(|result|result),
   _=async{loop{if EPOCH.load(Ordering::Acquire)!=epoch{break;}tokio::time::sleep(Duration::from_millis(50)).await;}}=>Err(failure(BackendErrorCode::Cancelled)),
  }
 });
    match result {
        Ok(live) if EPOCH.load(Ordering::Acquire) == epoch => {
            let live = Arc::new(live);
            monitor(live.clone());
            state().lock().unwrap().live = Some(live);
            state().lock().unwrap().error = false;
            drop(_auth);
            Ok(status())
        }
        Ok(live) => {
            drop(Pending(Some(live.session)));
            Err(failure(BackendErrorCode::Cancelled))
        }
        Err(error) => {
            state().lock().unwrap().error = true;
            Err(error)
        }
    }
}
async fn authorize() -> Result<Live, BackendError> {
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
    let token = token
        .as_ref()
        .map(SecretValue::expose_secret)
        .filter(|token| valid_token(token));
    let session = portal
        .create_session()
        .await
        .map_err(|_| failure(BackendErrorCode::PermissionDenied))?;
    let mut pending = Pending(Some(session));
    let session = pending.0.as_ref().unwrap();
    portal
        .select_devices(
            session,
            DeviceType::Keyboard.into(),
            token,
            PersistMode::ExplicitlyRevoked,
        )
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
    let stored = if let Some(token) = response.restore_token().filter(|token| valid_token(token)) {
        let secret = SecretValue::new(token);
        tokio::task::spawn_blocking(move || crate::credentials::write_remote_grant(secret))
            .await
            .is_ok_and(|result| result.is_ok())
    } else {
        false
    };
    let path = serde_json::to_value(session)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| failure(BackendErrorCode::Internal))?;
    Ok(Live {
        session: pending.0.take().unwrap(),
        path,
        owner: pinned,
        connection,
        alive: AtomicBool::new(true),
        stop: Default::default(),
        stored,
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
pub fn suspend() {
    EPOCH.fetch_add(1, Ordering::AcqRel);
    if let Some(live) = state().lock().unwrap().live.take() {
        live.alive.store(false, Ordering::Release);
        live.stop.notify_one();
    }
}
pub fn disable() -> Result<(), BackendError> {
    suspend();
    crate::credentials::remove_remote_grant()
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
pub(crate) fn capture(access: &crate::TextAccess) -> Option<CapturedTextTarget> {
    let live = state()
        .lock()
        .unwrap()
        .live
        .clone()
        .filter(|live| live.alive.load(Ordering::Acquire))?;
    let target = access.capture_keyboard().ok()?;
    Some(CapturedTextTarget {
        inserter: Arc::new(Frozen {
            live,
            target: Arc::new(target),
        }),
        host_context: Arc::new(NoopHostContextAdapter),
    })
}
struct Frozen {
    live: Arc<Live>,
    target: Arc<crate::text_access::KeyboardTarget>,
}
impl TextInserter for Frozen {
    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session = KeyboardSession {
            live: self.live.clone(),
            target: self.target.clone(),
            done: Arc::default(),
            cancelled: Arc::default(),
        };
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
    }
}
struct KeyboardSession {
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
        Box::pin(async move {
            if done.swap(true, Ordering::AcqRel) {
                return Err(failure(BackendErrorCode::InvalidState));
            }
            let symbols = symbols(&text)?;
            tokio::task::spawn_blocking(move || {
                target.validate(&text)?;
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
                    // Always release a dispatched key, including on cancellation/focus loss.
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
    fn unicode_keyboard_is_not_evdev_or_control_sequence_injection() {
        assert_eq!(symbols("A🙂").unwrap(), vec![65, 0x0101f642]);
        for value in ["\n", "a\tb", "\0"] {
            assert!(symbols(value).is_err());
        }
        assert!(symbols(&"x".repeat(4097)).is_err());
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
