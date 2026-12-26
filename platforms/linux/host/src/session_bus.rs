//! libdbus does not apply the method timeout to opening and registering a
//! connection. Desktop services use a separate, bounded handshake pool.
//! Late connections are discarded without dispatching a request. At most one
//! in-flight handshake per resolved address and two across the process allow
//! a replacement bus to recover without spawning a thread per timeout.
use dbus::{blocking::Connection, channel::Channel};

pub(crate) const BUS: &str = "org.freedesktop.DBus";
pub(crate) const BUS_PATH: &str = "/org/freedesktop/DBus";
use parking_lot::{Condvar, Mutex};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

const MAX_PENDING_HANDSHAKES: usize = 2;
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConnectError {
    NoAddress,
    Failed,
    CancelledOrTimedOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionAddress(String);

impl SessionAddress {
    fn open(&self) -> Option<(Channel, String)> {
        // dbus_bus_register holds a process-wide libdbus lock across Hello.
        // A stalled peer must not block registration on a replacement bus.
        // This private channel uses explicit method calls only and never
        // accesses libdbus's cached local unique name.
        let channel = dbus::channel::Channel::open_private(&self.0).ok()?;
        let mut hello = dbus::Message::new_method_call(BUS, BUS_PATH, BUS, "Hello").ok()?;
        hello.set_auto_start(false);
        let response = channel
            .send_with_reply_and_block(hello, Duration::from_secs(3))
            .ok()?;
        let name = response
            .get1::<&str>()
            .filter(|name| name.starts_with(':'))?;
        Some((channel, name.to_owned()))
    }
}

pub(crate) fn current_address() -> Option<SessionAddress> {
    resolve_session_address(
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
    )
}

pub(crate) fn connect_private(
    deadline: Instant,
    cancelled: Option<&AtomicBool>,
) -> Result<Connection, ConnectError> {
    connect_channel(deadline, cancelled).map(|(channel, _)| channel.into())
}

pub(crate) fn connect_channel(
    deadline: Instant,
    cancelled: Option<&AtomicBool>,
) -> Result<(Channel, String), ConnectError> {
    if next_wait(deadline, cancelled).is_none() {
        return Err(ConnectError::CancelledOrTimedOut);
    }
    let Some(address) = current_address() else {
        return Err(ConnectError::NoAddress);
    };
    global_pool().connect(&address, deadline, cancelled)
}

fn resolve_session_address(
    address: Option<&OsStr>,
    runtime_dir: Option<&OsStr>,
) -> Option<SessionAddress> {
    let resolved = match address {
        Some(raw) => parse_local_unix_addresses(raw.to_str()?, runtime_dir)?,
        None => runtime_bus_address(runtime_dir)?,
    };
    Some(SessionAddress(resolved))
}

fn runtime_bus_address(runtime_dir: Option<&OsStr>) -> Option<String> {
    let dir = runtime_dir.filter(|value| !value.is_empty())?;
    let dir_path = Path::new(dir);
    if !dir_path.is_absolute() {
        return None;
    }
    let euid = unsafe { libc::geteuid() };
    let dir_meta = std::fs::metadata(dir_path).ok()?;
    if !dir_meta.is_dir() || dir_meta.uid() != euid {
        return None;
    }
    let bus_path = dir_path.join("bus");
    let bus_meta = std::fs::symlink_metadata(&bus_path).ok()?;
    if !bus_meta.file_type().is_socket() || bus_meta.uid() != euid {
        return None;
    }
    let bytes = bus_path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.contains(&0) {
        return None;
    }
    Some(format!("unix:path={}", escape_dbus_value(bytes)))
}

fn parse_local_unix_addresses(raw: &str, runtime_dir: Option<&OsStr>) -> Option<String> {
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let mut valid = Vec::new();
    for entry in raw.split(';').filter(|entry| !entry.is_empty()) {
        if let Some(normalized) = validate_local_unix_entry(entry, runtime_dir) {
            valid.push(normalized);
        }
    }
    if valid.is_empty() {
        None
    } else {
        Some(valid.join(";"))
    }
}

fn validate_local_unix_entry(entry: &str, runtime_dir: Option<&OsStr>) -> Option<String> {
    let (transport, params) = entry.split_once(':')?;
    if transport != "unix" || params.is_empty() {
        return None;
    }
    let mut path = None;
    let mut abstract_name = false;
    let mut runtime = false;
    let mut guid = None;

    for pair in params.split(',') {
        let (key, value) = pair.split_once('=')?;
        if key.is_empty() || value.is_empty() {
            return None;
        }
        match key {
            "path" if path.is_none() => {
                let decoded = unescape_dbus_value(value)?;
                if !decoded.starts_with(b"/") {
                    return None;
                }
                path = Some(decoded);
            }
            "abstract" if !abstract_name => {
                let decoded = unescape_dbus_value(value)?;
                if decoded.is_empty() {
                    return None;
                }
                abstract_name = true;
            }
            "runtime" if !runtime && value == "yes" => {
                runtime = true;
            }
            "guid" if guid.is_none() => {
                let decoded = unescape_dbus_value(value)?;
                if decoded.is_empty() {
                    return None;
                }
                guid = Some(value);
            }
            _ => return None,
        }
    }

    let targets = usize::from(path.is_some()) + usize::from(abstract_name) + usize::from(runtime);
    if targets != 1 {
        return None;
    }

    if let Some(decoded_path) = path {
        let socket_path = Path::new(OsStr::from_bytes(&decoded_path));
        if !std::fs::metadata(socket_path).is_ok_and(|meta| meta.file_type().is_socket()) {
            return None;
        }
        Some(entry.to_owned())
    } else if abstract_name {
        Some(entry.to_owned())
    } else {
        let base = runtime_bus_address(runtime_dir)?;
        Some(match guid {
            Some(guid) => format!("{base},guid={guid}"),
            None => base,
        })
    }
}

fn escape_dbus_value(bytes: &[u8]) -> String {
    let mut escaped = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'/' | b'.') {
            escaped.push(byte as char);
        } else {
            let _ = write!(escaped, "%{byte:02x}");
        }
    }
    escaped
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn unescape_dbus_value(raw: &str) -> Option<Vec<u8>> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_nibble(bytes[index + 1])?;
            let lo = hex_nibble(bytes[index + 2])?;
            let value = (hi << 4) | lo;
            if value == 0 {
                return None;
            }
            decoded.push(value);
            index += 3;
        } else {
            if bytes[index] == 0 {
                return None;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    Some(decoded)
}

fn next_wait(deadline: Instant, cancelled: Option<&AtomicBool>) -> Option<Duration> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return None;
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return None;
    }
    Some(remaining.min(WAIT_POLL_INTERVAL))
}

// Bound slow handshakes. Each consumer owns its connection independently.
#[derive(Default)]
struct HandshakePool {
    pending: Mutex<Vec<SessionAddress>>,
    available: Condvar,
}

fn global_pool() -> &'static Arc<HandshakePool> {
    static POOL: OnceLock<Arc<HandshakePool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(HandshakePool::default()))
}

/// The thread owns this slot even if its caller times out. Drop also handles
/// a failed thread spawn or unwinding during the native handshake.
struct Handshake {
    pool: Arc<HandshakePool>,
    address: SessionAddress,
}

impl Drop for Handshake {
    fn drop(&mut self) {
        self.pool
            .pending
            .lock()
            .retain(|entry| entry != &self.address);
        self.pool.available.notify_all();
    }
}

impl HandshakePool {
    fn connect(
        self: &Arc<Self>,
        address: &SessionAddress,
        deadline: Instant,
        cancelled: Option<&AtomicBool>,
    ) -> Result<(Channel, String), ConnectError> {
        {
            let mut pending = self.pending.lock();
            loop {
                let wait =
                    next_wait(deadline, cancelled).ok_or(ConnectError::CancelledOrTimedOut)?;
                if pending.len() < MAX_PENDING_HANDSHAKES && !pending.contains(address) {
                    pending.push(address.clone());
                    break;
                }
                self.available.wait_for(&mut pending, wait);
            }
        }

        let slot = Handshake {
            pool: self.clone(),
            address: address.clone(),
        };
        let (ready, outcome) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("openless-session-connect".into())
            .spawn(move || {
                let result = slot.address.open();
                drop(slot);
                let _ = ready.send(result);
            })
            .map_err(|_| ConnectError::Failed)?;
        while let Some(wait) = next_wait(deadline, cancelled) {
            match outcome.recv_timeout(wait) {
                Ok(Some(connection)) => {
                    next_wait(deadline, cancelled).ok_or(ConnectError::CancelledOrTimedOut)?;
                    return Ok(connection);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(ConnectError::Failed)
                }
            }
        }
        Err(ConnectError::CancelledOrTimedOut)
    }

    #[cfg(test)]
    fn in_flight_count(&self) -> usize {
        self.pending.lock().len()
    }
}

pub(crate) struct SessionBus {
    active: Option<(SessionAddress, Connection)>,
    pool: Arc<HandshakePool>,
}

impl Default for SessionBus {
    fn default() -> Self {
        Self {
            active: None,
            pool: Arc::clone(global_pool()),
        }
    }
}

impl SessionBus {
    #[cfg(test)]
    fn isolated() -> Self {
        Self {
            active: None,
            pool: Arc::new(HandshakePool::default()),
        }
    }

    pub(crate) fn disconnect(&mut self) {
        self.active = None;
    }

    pub(crate) fn connect(&mut self, deadline: Instant) -> Option<&Connection> {
        let Some(session) = current_address() else {
            self.disconnect();
            return None;
        };
        self.connect_to(session, deadline)
    }

    fn connect_to(&mut self, session: SessionAddress, deadline: Instant) -> Option<&Connection> {
        if let Some((key, connection)) = self.active.as_ref() {
            if key == &session {
                // No subscriptions on this private channel. Discard late replies and
                // bus notifications before reusing it.
                while connection.channel().pop_message().is_some() {}
            }
        }
        if self
            .active
            .as_ref()
            .is_none_or(|(key, connection)| key != &session || !connection.channel().is_connected())
        {
            self.disconnect();
            let (channel, _) = self.pool.connect(&session, deadline, None).ok()?;
            self.active = Some((session, channel.into()));
        }
        self.active.as_ref().map(|(_, connection)| connection)
    }
}

#[cfg(test)]
mod tests;
