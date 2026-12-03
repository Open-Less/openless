//! Optional IBus Engine bridge. Explicit registration only; never writes to a
//! foreign InputContext or silently switches the user's selected input method.
use futures_util::future::BoxFuture;
use openless_core::{
    ports::{CapturedTextTarget, NoopHostContextAdapter},
    BackendError, BackendErrorCode, DictationContext, InsertOutcome, InsertWriteResult, SessionId,
    TextInserter, TextInsertionSession,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    os::fd::AsRawFd,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
const SCRIPT: &str = include_str!("ibus_engine.py");
struct Bridge {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    generation: u64,
    sequence: u64,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn slot() -> &'static Mutex<Option<Bridge>> {
    static BRIDGE: OnceLock<Mutex<Option<Bridge>>> = OnceLock::new();
    BRIDGE.get_or_init(Default::default)
}
fn failure(unknown: bool) -> BackendError {
    BackendError::new(
        if unknown {
            BackendErrorCode::OutcomeUnknown
        } else {
            BackendErrorCode::Unsupported
        },
        if unknown {
            "IBus commit receipt was lost; inspect the original field before retrying"
        } else {
            "IBus OpenLess engine is unavailable or not selected; no input method was switched"
        },
    )
}
fn nonblocking(fd: i32) -> std::io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
impl Bridge {
    fn call(
        &mut self,
        op: &str,
        ticket: Option<&str>,
        text: Option<&str>,
    ) -> Result<Value, BackendError> {
        self.sequence += 1;
        let id = self.sequence;
        let mut bytes = serde_json::to_vec(&json!({"id":id,"op":op,"ticket":ticket,"text":text}))
            .map_err(|_| failure(false))?;
        if bytes.len() > 262143 {
            return Err(failure(false));
        }
        bytes.push(b'\n');
        let deadline =
            Instant::now() + Duration::from_millis(if op == "commit" { 1200 } else { 350 });
        let mut written = 0;
        while written < bytes.len() {
            match self.input.write(&bytes[written..]) {
                Ok(0) => return Err(failure(op == "commit")),
                Ok(n) => written += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    wait(self.input.as_raw_fd(), libc::POLLOUT, deadline)?;
                }
                Err(_) => return Err(failure(op == "commit")),
            }
        }
        let mut response = Vec::new();
        loop {
            if response.len() > 65536 {
                return Err(failure(op == "commit"));
            }
            let mut buffer = [0u8; 4096];
            match self.output.read(&mut buffer) {
                Ok(0) => return Err(failure(op == "commit")),
                Ok(n) => {
                    response.extend_from_slice(&buffer[..n]);
                    if response.last() == Some(&b'\n') {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    wait(self.output.as_raw_fd(), libc::POLLIN, deadline)?
                }
                Err(_) => return Err(failure(op == "commit")),
            }
        }
        let value: Value =
            serde_json::from_slice(&response).map_err(|_| failure(op == "commit"))?;
        if value["id"].as_u64() != Some(id) {
            return Err(failure(op == "commit"));
        }
        Ok(value["result"].clone())
    }
}
fn wait(fd: i32, events: i16, deadline: Instant) -> Result<(), BackendError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(failure(true));
    }
    let mut poll = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    if unsafe { libc::poll(&mut poll, 1, remaining.as_millis().min(1200) as i32) } <= 0 {
        return Err(failure(true));
    }
    Ok(())
}
pub fn enable() -> Result<Value, BackendError> {
    let mut state = slot().lock().unwrap();
    if let Some(bridge) = state.as_mut() {
        if let Ok(value) = bridge.call("status", None, None) {
            return Ok(value);
        }
    }
    *state = None;
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    let mut child = Command::new("/usr/bin/python3")
        .args(["-u", "-c", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failure(false))?;
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let mut bridge = Bridge {
        child,
        input,
        output,
        generation: GENERATION.fetch_add(1, Ordering::AcqRel),
        sequence: 0,
    };
    nonblocking(bridge.input.as_raw_fd()).map_err(|_| failure(false))?;
    nonblocking(bridge.output.as_raw_fd()).map_err(|_| failure(false))?;
    // GI/IBus initialization may need more than one scheduling slice. No auto-retry
    // after this explicit attempt and no daemon/default-engine manipulation.
    let value = bridge.call("status", None, None)?;
    if value["registered"] != true {
        return Err(failure(false));
    }
    *state = Some(bridge);
    Ok(value)
}
pub fn disable() {
    *slot().lock().unwrap() = None;
}
pub fn status() -> Value {
    let mut state = slot().lock().unwrap();
    match state
        .as_mut()
        .and_then(|bridge| bridge.call("status", None, None).ok())
    {
        Some(value) => value,
        None => {
            *state = None;
            json!({"registered":false,"selected":false})
        }
    }
}
fn request(
    generation: u64,
    op: &str,
    ticket: &str,
    text: Option<&str>,
) -> Result<Value, BackendError> {
    let mut state = slot().lock().unwrap();
    let bridge = state
        .as_mut()
        .filter(|bridge| bridge.generation == generation)
        .ok_or_else(|| failure(false))?;
    let result = bridge.call(op, Some(ticket), text);
    if result.is_err() {
        *state = None;
    }
    result
}
struct Ticket {
    generation: u64,
    id: String,
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let generation = self.generation;
        let id = self.id.clone();
        let _ = std::thread::Builder::new()
            .name("openless-ibus-release".into())
            .spawn(move || {
                let _ = request(generation, "cancel", &id, None);
            });
    }
}
pub(crate) fn capture() -> Option<CapturedTextTarget> {
    if crate::session_lifecycle::capture_blocked() {
        return None;
    }
    let mut state = slot().lock().unwrap();
    let bridge = state.as_mut()?;
    let generation = bridge.generation;
    let id = match bridge.call("capture", None, None) {
        Ok(value) => value.as_str().map(str::to_owned),
        Err(_) => {
            *state = None;
            return None;
        }
    }?;
    Some(CapturedTextTarget {
        inserter: Arc::new(Frozen(Arc::new(Ticket { generation, id }))),
        host_context: Arc::new(NoopHostContextAdapter),
    })
}
struct Frozen(Arc<Ticket>);
impl TextInserter for Frozen {
    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session = Session {
            ticket: self.0.clone(),
            done: Arc::default(),
        };
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
    }
}
struct Session {
    ticket: Arc<Ticket>,
    done: Arc<AtomicBool>,
}
impl TextInsertionSession for Session {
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
                .map_err(|_| failure(true))??;
            Ok(())
        })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let target = self.ticket.clone();
        let done = self.done.clone();
        Box::pin(async move {
            if done.swap(true, Ordering::AcqRel) || crate::session_lifecycle::capture_blocked() {
                return Err(failure(false));
            }
            tokio::task::spawn_blocking(move || {
                match request(target.generation, "commit", &target.id, Some(&text)) {
                    Ok(value) if value == "inserted" => Ok(InsertOutcome::Inserted),
                    Ok(value) if value == "not_written" => Err(failure(false)),
                    _ => Err(failure(true)),
                }
            })
            .await
            .map_err(|_| failure(true))?
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.done.store(true, Ordering::Release);
        let target = self.ticket.clone();
        Box::pin(async move {
            let _ = tokio::task::spawn_blocking(move || {
                request(target.generation, "cancel", &target.id, None)
            })
            .await;
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn engine_proof_rejects_sensitive_fields_selections_and_stale_epochs() {
        let output = Command::new("/usr/bin/python3")
            .args(["-c", SCRIPT, "--self-test"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    #[test]
    fn disabled_engine_never_activates_or_switches_a_daemon() {
        assert!(failure(true).code == BackendErrorCode::OutcomeUnknown);
        // The bridge is absent unless the enable API was explicitly requested.
        assert!(slot().lock().unwrap().is_none());
        assert!(capture().is_none());
    }
}
